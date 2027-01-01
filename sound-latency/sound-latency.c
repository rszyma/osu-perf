// Measures how long a sound takes from the moment a program wants to play it, like a hit sound:
//
//   osu-perf-sound-latency -o DX1 8x2 64x3              the steps in Linux, for two buffers
//   osu-perf-sound-latency -o DX1 -i Generic 8x2 64x3   and with a cable from the output to an input
//   osu-perf-sound-latency -b -o DX1                    finds the best buffer and sample rate
//
// It writes like BASS does with exclusive ALSA: one period, then it starts the card, then each period that fits. A click comes at a random
// moment, and goes into the next write. The input records it, and both cards use the same clock.
#include <alsa/asoundlib.h>
#include <errno.h>
#include <getopt.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { FAILED = 1, USAGE = 2, CHANNELS = 2, MOST_CLICKS = 1000 };
#define CLICK_HZ 3000.
#define CLICK_HALF 0.0005  // seconds from the start of the click to its peak
#define LONGEST 0.3        // seconds in which a click has to arrive
#define PAUSE 0.4          // seconds between two clicks, and up to 0.1 more
#define CLEAR 10.          // how far a click has to stand out from the noise

static const snd_pcm_format_t formats[] = {SND_PCM_FORMAT_S32_LE, SND_PCM_FORMAT_S24_3LE, SND_PCM_FORMAT_S16_LE};

struct card {
  snd_pcm_t *pcm;
  snd_pcm_format_t format;
  unsigned rate, channels;
  snd_pcm_uframes_t period, buffer;
  int bytes;  // of one sample
};

struct click {
  double hit, write, queued, ahead;  // when it was wanted, and in seconds: until the write, and before it
};

// How many frames the input had at a time.
struct mark {
  double time;
  size_t frames;
};

struct input {
  struct card card;
  float *sound;
  size_t frames, room;
  struct mark *marks;
  size_t mark_count, mark_room;
  atomic_int stop;
  int failed;
};

static double now(void) {
  struct timespec time;
  clock_gettime(CLOCK_MONOTONIC, &time);
  return time.tv_sec + time.tv_nsec / 1e9;
}

static void nap(double seconds) {
  struct timespec time = {(time_t)seconds, (long)((seconds - (time_t)seconds) * 1e9)};
  nanosleep(&time, NULL);
}

static int fail(const char *what, int error) {
  fprintf(stderr, "%s: %s\n", what, snd_strerror(error));
  if (error == -EBUSY) fprintf(stderr, "Another program has the card, and did not give it away.\n");
  return error;
}

static void *grown(void *old, size_t count, size_t size) {
  void *new = realloc(old, count * size);
  if (!new) {
    fprintf(stderr, "out of memory\n");
    exit(FAILED);
  }
  return new;
}

// The helpers which keep a card from the sound server. They end with this program.
static struct holder {
  int card;
  pid_t pid;
} holders[2];
static int holder_count;

static void give_back(void) {
  for (int i = 0; i < holder_count; i++) {
    kill(holders[i].pid, SIGTERM);
    waitpid(holders[i].pid, NULL, 0);
  }
  holder_count = 0;
}

static int card_number(const char *name) {
  char card[64];
  const char *from = strchr(name, ':');
  if (!from) return -1;
  from++;
  if (strncmp(from, "CARD=", 5) == 0) from += 5;
  snprintf(card, sizeof card, "%.*s", (int)strcspn(from, ","), from);
  return snd_card_get_index(card);
}

// Takes the card from the sound server, like the launcher does. Returns whether it is taken now.
static int take(const char *name) {
  int card = card_number(name), out[2];
  if (card < 0 || holder_count == 2) return 0;
  for (int i = 0; i < holder_count; i++)
    if (holders[i].card == card) return 0;
  if (pipe(out)) return 0;
  pid_t pid = fork();
  if (pid == 0) {
    char number[16];
    const char *user = getenv("SUDO_UID"), *group = getenv("SUDO_GID");
    // With sudo, the sound server is still the one of the user.
    if (geteuid() == 0 && user && group) {
      char bus[64];
      unsigned uid = (unsigned)strtoul(user, NULL, 10);
      snprintf(bus, sizeof bus, "unix:path=/run/user/%u/bus", uid);
      setenv("DBUS_SESSION_BUS_ADDRESS", bus, 1);
      if (setgid((gid_t)strtoul(group, NULL, 10)) || setuid(uid)) _exit(FAILED);
    }
    struct sched_param normal = {0};
    sched_setscheduler(0, SCHED_OTHER, &normal);
    snprintf(number, sizeof number, "%d", card);
    dup2(out[1], STDOUT_FILENO);
    close(out[0]);
    close(out[1]);
    execl(CARD_TOOL, CARD_TOOL, "take", number, (char *)NULL);
    _exit(FAILED);
  }
  close(out[1]);
  char answer[5];
  int taken = pid > 0 && read(out[0], answer, sizeof answer) == sizeof answer && memcmp(answer, "taken", 5) == 0;
  close(out[0]);
  if (taken) holders[holder_count++] = (struct holder){card, pid};
  else if (pid > 0) waitpid(pid, NULL, 0);
  return taken;
}

static int open_pcm(snd_pcm_t **pcm, const char *name, snd_pcm_stream_t way) {
  int error = snd_pcm_open(pcm, name, way, SND_PCM_NONBLOCK);
  if (error != -EBUSY || !take(name)) return error;
  // The sound server closes the card soon after it gave it away.
  for (double end = now() + 5; error == -EBUSY && now() < end; nap(0.05)) error = snd_pcm_open(pcm, name, way, SND_PCM_NONBLOCK);
  return error;
}

static int open_card(struct card *card, const char *name, snd_pcm_stream_t way) {
  snd_pcm_hw_params_t *hw;
  snd_pcm_sw_params_t *sw;
  int error;
  card->pcm = NULL;
  if ((error = open_pcm(&card->pcm, name, way)) < 0) return fail(name, error);
  snd_pcm_hw_params_alloca(&hw);
  snd_pcm_sw_params_alloca(&sw);
  size_t i = 0, count = sizeof formats / sizeof *formats;
  if ((error = snd_pcm_hw_params_any(card->pcm, hw)) < 0 ||
      (error = snd_pcm_hw_params_set_access(card->pcm, hw, SND_PCM_ACCESS_RW_INTERLEAVED)) < 0)
    return fail(name, error);
  while (i < count && snd_pcm_hw_params_set_format(card->pcm, hw, formats[i]) < 0) i++;
  if (i == count) return fail("no known sample format", -EINVAL);
  card->format = formats[i];
  card->bytes = snd_pcm_format_physical_width(card->format) / 8;
  card->channels = CHANNELS;
  snd_pcm_uframes_t least = 1;
  if ((error = snd_pcm_hw_params_set_rate_resample(card->pcm, hw, 0)) < 0 ||
      (error = snd_pcm_hw_params_set_channels_near(card->pcm, hw, &card->channels)) < 0 ||
      (error = snd_pcm_hw_params_set_rate_near(card->pcm, hw, &card->rate, NULL)) < 0 ||
      (error = snd_pcm_hw_params_set_period_size_near(card->pcm, hw, &card->period, NULL)) < 0 ||
      (error = snd_pcm_hw_params_set_buffer_size_near(card->pcm, hw, &card->buffer)) < 0 ||
      (error = snd_pcm_hw_params(card->pcm, hw)) < 0 ||
      (error = snd_pcm_hw_params_get_period_size(hw, &card->period, NULL)) < 0 ||
      (error = snd_pcm_hw_params_get_buffer_size(hw, &card->buffer)) < 0)
    return fail(name, error);
  if (way == SND_PCM_STREAM_PLAYBACK) least = card->buffer * 2;  // Only snd_pcm_start starts it.
  if ((error = snd_pcm_sw_params_current(card->pcm, sw)) < 0 ||
      (error = snd_pcm_sw_params_set_tstamp_mode(card->pcm, sw, SND_PCM_TSTAMP_ENABLE)) < 0 ||
      (error = snd_pcm_sw_params_set_tstamp_type(card->pcm, sw, SND_PCM_TSTAMP_TYPE_MONOTONIC)) < 0 ||
      (error = snd_pcm_sw_params_set_start_threshold(card->pcm, sw, least)) < 0 ||
      (error = snd_pcm_sw_params_set_avail_min(card->pcm, sw, card->period)) < 0 ||
      (error = snd_pcm_sw_params(card->pcm, sw)) < 0)
    return fail(name, error);
  return 0;
}

static void close_card(struct card *card) {
  if (card->pcm) snd_pcm_close(card->pcm);
  card->pcm = NULL;
}

// A short pulse without a constant part, which cables and inputs do not let through. `time` is from its peak.
static double pulse(double time) {
  double a = M_PI * CLICK_HZ * time;
  return (1 - 2 * a * a) * exp(-a * a);
}

static void put(uint8_t *to, snd_pcm_format_t format, double value) {
  int32_t sample = (int32_t)lrint(value * 2147483000.);
  if (format == SND_PCM_FORMAT_S32_LE) memcpy(to, &sample, 4);
  if (format == SND_PCM_FORMAT_S24_3LE) memcpy(to, (uint8_t *)&sample + 1, 3);
  if (format == SND_PCM_FORMAT_S16_LE) memcpy(to, (uint8_t *)&sample + 2, 2);
}

static float get(const uint8_t *from, snd_pcm_format_t format) {
  int32_t sample = 0;
  if (format == SND_PCM_FORMAT_S32_LE) memcpy(&sample, from, 4);
  if (format == SND_PCM_FORMAT_S24_3LE) memcpy((uint8_t *)&sample + 1, from, 3);
  if (format == SND_PCM_FORMAT_S16_LE) memcpy((uint8_t *)&sample + 2, from, 2);
  return (float)(sample / 2147483648.);
}

// Asks for the priority that BASS asks for. Returns whether the thread may run before all normal programs.
static int hurry(void) {
  struct sched_param priority = {.sched_priority = 2};
  return pthread_setschedparam(pthread_self(), SCHED_RR, &priority) == 0;
}

static void *record(void *data) {
  struct input *input = data;
  struct card *card = &input->card;
  size_t size = (size_t)card->bytes * card->channels;
  uint8_t *block = grown(NULL, card->buffer, size);
  snd_pcm_status_t *status;
  snd_pcm_status_alloca(&status);
  hurry();
  int error = snd_pcm_start(card->pcm);
  while (error >= 0 && !atomic_load(&input->stop)) {
    if ((error = snd_pcm_wait(card->pcm, 1000)) < 0) break;
    snd_pcm_sframes_t got = snd_pcm_readi(card->pcm, block, card->buffer);
    if (got == -EAGAIN) continue;
    if ((error = (int)got) < 0) break;
    if (input->frames + (size_t)got > input->room) {
      input->room = (input->frames + (size_t)got) * 2;
      input->sound = grown(input->sound, input->room, sizeof *input->sound);
    }
    for (snd_pcm_sframes_t i = 0; i < got; i++) {
      float sum = 0;
      for (unsigned c = 0; c < card->channels; c++) sum += get(block + (size_t)i * size + c * (size_t)card->bytes, card->format);
      input->sound[input->frames++] = sum;
    }
    if ((error = snd_pcm_status(card->pcm, status)) < 0) break;
    snd_htimestamp_t time;
    snd_pcm_status_get_htstamp(status, &time);
    if (input->mark_count == input->mark_room) {
      input->mark_room = input->mark_room ? input->mark_room * 2 : 1024;
      input->marks = grown(input->marks, input->mark_room, sizeof *input->marks);
    }
    input->marks[input->mark_count++] =
        (struct mark){time.tv_sec + time.tv_nsec / 1e9, input->frames + snd_pcm_status_get_avail(status)};
  }
  if (error < 0) {
    fail("the input stopped", error);
    input->failed = 1;
  }
  free(block);
  return NULL;
}

// Plays the clicks, and returns how many. A click during an xrun is left out.
// With `trial`, it plays only silence for so many seconds, and returns 1 as soon as the buffer runs dry, or 0.
static int play(struct card *card, struct click *clicks, int count, double level, int *xruns, double trial) {
  size_t size = (size_t)card->bytes * card->channels;
  uint8_t *block = grown(NULL, card->buffer, size);
  snd_pcm_status_t *status;
  snd_pcm_status_alloca(&status);
  int64_t frame = 0, start = INT64_MIN / 2, half = (int64_t)ceil(CLICK_HALF * card->rate);
  int done = 0, error = 0, dry = 0;
  double hit = now() + PAUSE, end = 0, begin = now(), limit = begin + count * (PAUSE + 0.1) * 1.5 + 3;
  *xruns = 0;
  while (done < count || now() < end || trial) {
    if (trial && now() > begin + trial) break;
    if (!trial && (now() > limit || (!done && now() > begin + 4))) {
      snd_pcm_status(card->pcm, status);
      fprintf(stderr, "%sgave up after %.0f s: %d of %d clicks, %d xruns, %lld samples written, the card is \"%s\"\n",
              isatty(STDERR_FILENO) ? "\r\33[K" : "", now() - begin, done, count, dry, (long long)frame,
              snd_pcm_state_name(snd_pcm_status_get_state(status)));
      break;
    }
    if (snd_pcm_state(card->pcm) == SND_PCM_STATE_RUNNING && (error = snd_pcm_wait(card->pcm, 1000)) == 0) error = -EIO;
    if (error >= 0) error = snd_pcm_status(card->pcm, status);
    if (error >= 0 && snd_pcm_status_get_state(status) == SND_PCM_STATE_XRUN) error = -EPIPE;
    snd_pcm_uframes_t room = error < 0 ? 0 : snd_pcm_status_get_avail(status);
    room -= room % card->period;
    // Some USB cards empty the buffer as they start. What helps differs, so after an xrun it tries the other way.
    int starts = error >= 0 && snd_pcm_status_get_state(status) == SND_PCM_STATE_PREPARED;
    if (room && !(starts && dry % 2)) room = card->period;
    if (error >= 0 && room) {
      double time = now();
      struct click click = {.hit = -1};
      if (done < count && time >= hit) {
        snd_pcm_sframes_t queued = (snd_pcm_sframes_t)(card->buffer - snd_pcm_status_get_avail(status));
        click = (struct click){hit, time - hit, (double)queued / card->rate,
                               (double)(snd_pcm_status_get_delay(status) - queued) / card->rate};
        start = frame;
      }
      for (snd_pcm_uframes_t i = 0; i < room; i++) {
        int64_t at = frame + (int64_t)i - start;
        double value = at <= 2 * half ? level * pulse((double)(at - half) / card->rate) : 0;
        for (unsigned c = 0; c < card->channels; c++) put(block + (i * card->channels + c) * (size_t)card->bytes, card->format, value);
      }
      snd_pcm_sframes_t wrote = snd_pcm_writei(card->pcm, block, room);
      error = wrote < 0 ? (int)wrote : 0;
      if (wrote > 0) frame += wrote;
      if (wrote > 0 && starts) error = snd_pcm_start(card->pcm);
      if (wrote > 0 && click.hit >= 0) {
        clicks[done++] = click;
        hit = time + PAUSE + 0.1 * rand() / RAND_MAX;
        end = time + LONGEST + 0.1;
      }
    }
    if (error == -EPIPE) {
      dry++;
      // Some cards need more than one start, which is before the first click.
      if (now() > begin + PAUSE) ++*xruns;
      if (trial && *xruns) {
        done = 1;
        error = 0;
        break;
      }
      if (done && now() - clicks[done - 1].hit < LONGEST) done--;
      start = INT64_MIN / 2;
      error = snd_pcm_prepare(card->pcm);
    }
    if (error < 0) break;
  }
  free(block);
  if (error < 0) return fail("the output stopped", error);
  return done;
}

// How much the input sounds like the click with its peak at this frame.
static double match(const struct input *input, size_t at, const double *shape, size_t half) {
  double sum = 0;
  for (size_t i = 0; i <= 2 * half; i++) sum += shape[i] * input->sound[at - half + i];
  return sum;
}

// When the input had recorded the peak of the click, or -1 if it did not hear one.
static double heard(const struct input *input, const struct click *click) {
  double rate = input->card.rate, first = INFINITY, noise = 0, best = 0;
  // The input tells its position late at times, but never early.
  for (size_t i = 0; i < input->mark_count; i++) {
    const struct mark *mark = &input->marks[i];
    if (fabs(mark->time - click->hit) < LONGEST) first = fmin(first, mark->time - (double)mark->frames / rate);
  }
  size_t half = (size_t)ceil(CLICK_HALF * rate), quiet = (size_t)(0.05 * rate), peak = 0;
  double at = (click->hit - first) * rate;
  if (!isfinite(at) || at < (double)(quiet + half)) return -1;
  size_t from = (size_t)at, to = from + (size_t)(LONGEST * rate);
  if (to + half + 1 >= input->frames) return -1;
  double shape[2 * half + 1];
  for (size_t i = 0; i <= 2 * half; i++) shape[i] = pulse(((double)i - (double)half) / rate);
  for (size_t i = from - quiet; i < from; i++) noise += pow(match(input, i, shape, half), 2);
  for (size_t i = from; i < to; i++) {
    double here = fabs(match(input, i, shape, half));
    if (here > best) best = here, peak = i;
  }
  if (best < 1e-4 || best < CLEAR * sqrt(noise / (double)quiet)) return -1;
  // The peak can be between two samples.
  double before = fabs(match(input, peak - 1, shape, half)), after = fabs(match(input, peak + 1, shape, half));
  double bend = before - 2 * best + after, shift = bend < 0 ? 0.5 * (before - after) / bend : 0;
  return first + ((double)peak + shift + 1) / rate;
}

static int by_size(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}

static double median(double *all, int count) {
  qsort(all, (size_t)count, sizeof *all, by_size);
  return count % 2 ? all[count / 2] : (all[count / 2 - 1] + all[count / 2]) / 2;
}

struct options {
  const char *output, *input;
  unsigned rate;
  int clicks, best;
  double level;
};

// What came out of a measurement.
struct result {
  struct card card;
  double latency;  // in ms
  int xruns;
};

static int measure(const struct options *options, unsigned rate, unsigned period, unsigned periods, struct result *result) {
  struct card card = {.rate = rate, .period = period, .buffer = (snd_pcm_uframes_t)period * periods};
  struct input input = {.card = {.rate = rate, .period = 64, .buffer = 16384}};
  struct click *clicks = grown(NULL, (size_t)options->clicks, sizeof *clicks);
  pthread_t thread;
  static double steps[4][MOST_CLICKS], total[MOST_CLICKS];
  static int titled;
  int xruns = 0, done = -1, recording = 0, arrived = 0;
  char name[48];
  if (options->input) {
    if (open_card(&input.card, options->input, SND_PCM_STREAM_CAPTURE) < 0) goto end;
    // The output opens while the input waits: a card for both must have the same rate then.
  }
  if (open_card(&card, options->output, SND_PCM_STREAM_PLAYBACK) < 0) goto end;
  if (!titled++) {
    if (options->best) printf("%s, %s, medians in ms\n", options->output, snd_pcm_format_name(card.format));
    else printf("%s, %u Hz, %s, medians in ms\n", options->output, card.rate, snd_pcm_format_name(card.format));
    if (card.rate != rate) printf("The card does not support %u Hz, so it runs at %u Hz.\n", rate, card.rate);
    printf("\n");
    printf("%-*s %10s %10s %10s", options->best ? 18 : 10, "buffer", "next write", "in buffer", "on its way");
    if (options->input) printf(" %10s   %-22s", "the rest", "all, measured");
    printf(" %s\n", "clicks");
    fflush(stdout);
  }
  snprintf(name, sizeof name, "%lux%lu", card.period, card.buffer / card.period);
  if (card.buffer % card.period) snprintf(name, sizeof name, "%lu/%lu", card.period, card.buffer);
  if (options->best) snprintf(name + strlen(name), sizeof name - strlen(name), " at %u", card.rate);
  static struct { snd_pcm_uframes_t period, buffer; unsigned rate; } measured[64];
  static unsigned count;
  int known = 0;
  for (unsigned i = 0; i < count; i++) known |= measured[i].period == card.period && measured[i].buffer == card.buffer && measured[i].rate == card.rate;
  if (card.period != period || card.buffer != (snd_pcm_uframes_t)period * periods) {
    printf("%ux%u: the card makes it %s%s\n", period, periods, name, known ? ", see above" : "");
    fflush(stdout);
    if (known) {
      done = 1;
      goto end;
    }
  }
  if (count < sizeof measured / sizeof *measured) {
    measured[count].period = card.period;
    measured[count].rate = card.rate;
    measured[count++].buffer = card.buffer;
  }
  if (options->input) {
    if (pthread_create(&thread, NULL, record, &input)) goto end;
    recording = 1;
    nap(0.2);
  }
  int terminal = isatty(STDERR_FILENO);
  if (terminal) fprintf(stderr, "%-10s %d clicks, about %.0f s ...", name, options->clicks, options->clicks * (PAUSE + 0.05) + 1);
  done = play(&card, clicks, options->clicks, options->level, &xruns, 0);
  if (terminal) fprintf(stderr, "\r\33[K");
  if (recording) {
    atomic_store(&input.stop, 1);
    pthread_join(thread, NULL);
  }
  if (done <= 0 || input.failed) {
    if (done == 0) fprintf(stderr, "%s: no click without an xrun, so this buffer is probably too small\n", name);
    done = -1;
    goto end;
  }

  for (int i = 0; i < done; i++) {
    const struct click *click = &clicks[i];
    steps[0][i] = click->write * 1e3;
    steps[1][i] = click->queued * 1e3;
    steps[2][i] = click->ahead * 1e3;
    double to_card = steps[0][i] + steps[1][i] + steps[2][i];
    double peak = options->input ? heard(&input, click) : -1;
    if (peak >= 0) {
      total[arrived] = (peak - ceil(CLICK_HALF * card.rate) / card.rate - click->hit) * 1e3;
      steps[3][arrived] = total[arrived] - to_card;
      arrived++;
    }
  }
  char range[64] = "";
  double in_linux[3] = {median(steps[0], done), median(steps[1], done), median(steps[2], done)};
  *result = (struct result){card, in_linux[0] + in_linux[1] + in_linux[2], xruns};
  printf("%-*s %10.2f %10.2f %10.2f", options->best ? 18 : 10, name, in_linux[0], in_linux[1], in_linux[2]);
  if (options->input && arrived) {
    double all = median(total, arrived), rest = median(steps[3], arrived);
    result->latency = all;
    snprintf(range, sizeof range, "%.2f (%.2f to %.2f)", all, total[0], total[arrived - 1]);
    printf(" %10.2f   %-22s", rest, range);
  } else if (options->input) {
    printf(" %10s   %-22s", "?", "heard no click");
  }
  printf(" %d%s", options->input ? arrived : done, xruns ? "" : "\n");
  if (xruns) printf(", %d xrun%s\n", xruns, xruns == 1 ? "" : "s");
  fflush(stdout);
  if (options->input && !arrived) done = -1;

end:
  close_card(&card);
  close_card(&input.card);
  free(input.sound);
  free(input.marks);
  free(clicks);
  return done < 0 ? FAILED : 0;
}

// How many samples the card reads before it plays them, or 0 if that is unknown. When it reads old sound, that crackles, but the driver
// does not tell. The controllers with AZX_DCAPS_PRESET_AMD_SB in the kernel (sound/hda/controllers/intel.c, AMD_FIFO_SIZE).
static snd_pcm_uframes_t reads_ahead(const char *name) {
  unsigned id[2] = {0, 0};
  const char *files[2] = {"vendor", "device"};
  for (int i = 0; i < 2; i++) {
    char path[80];
    snprintf(path, sizeof path, "/sys/class/sound/card%d/device/%s", card_number(name), files[i]);
    FILE *file = fopen(path, "r");
    if (!file) return 0;
    if (fscanf(file, "%x", &id[i]) != 1) id[i] = 0;
    fclose(file);
  }
  return id[0] == 0x1022 && (id[1] == 0x1457 || id[1] == 0x1487 || id[1] == 0x15e3) ? 32 : 0;
}

#define TRY 1.6      // seconds for each size
#define CONFIRM 5.   // and for the smallest one
#define LONGEST_PERIOD 0.025

// What -b tried, with the sizes that the card made of it.
static struct try {
  unsigned rate, periods, period;
  int dry;
} tries[512];
static int try_count;

static void note(unsigned rate, unsigned periods, unsigned period, int dry) {
  for (int i = 0; i < try_count; i++)
    if (tries[i].rate == rate && tries[i].periods == periods && tries[i].period == period) {
      tries[i].dry |= dry;
      return;
    }
  if (try_count < (int)(sizeof tries / sizeof *tries)) tries[try_count++] = (struct try){rate, periods, period, dry};
}

// Whether this size had an xrun, or -1 if it was not tried.
static int was_dry(unsigned rate, unsigned periods, unsigned period) {
  for (int i = 0; i < try_count; i++)
    if (tries[i].rate == rate && tries[i].periods == periods && tries[i].period == period) return tries[i].dry;
  return -1;
}

static int by_try(const void *a, const void *b) {
  const struct try *x = a, *y = b;
  if (x->rate != y->rate) return x->rate < y->rate ? -1 : 1;
  if (x->periods != y->periods) return x->periods < y->periods ? -1 : 1;
  return x->period < y->period ? -1 : x->period > y->period;
}

// One row for each sample rate and number of periods.
static void print_tries(void) {
  qsort(tries, (size_t)try_count, sizeof *tries, by_try);
  printf("\nWhat it tried:\n\n%-12s %-8s %-28s %s\n", "sample rate", "periods", "period sizes with xruns", "and without");
  for (int from = 0, to; from < try_count; from = to) {
    char sizes[2][256] = {"", ""};
    for (to = from; to < try_count && tries[to].rate == tries[from].rate && tries[to].periods == tries[from].periods; to++) {
      char *list = sizes[!tries[to].dry];
      size_t length = strlen(list);
      snprintf(list + length, sizeof sizes[0] - length, "%s%u", length ? " " : "", tries[to].period);
    }
    printf("%-12u %-8u %-28s %s\n", tries[from].rate, tries[from].periods, sizes[0][0] ? sizes[0] : "-", sizes[1][0] ? sizes[1] : "-");
  }
}

// Whether the card plays this buffer for some seconds without an xrun. It can change the size to one that it supports.
static int holds(const struct options *options, unsigned rate, snd_pcm_uframes_t *period, unsigned *periods, double seconds) {
  struct card card = {.rate = rate, .period = *period, .buffer = *period * *periods};
  int xruns, dry = 1;
  if (isatty(STDERR_FILENO)) fprintf(stderr, "\r\33[Ktrying %lux%u at %u Hz ...", *period, *periods, rate);
  if (open_card(&card, options->output, SND_PCM_STREAM_PLAYBACK) >= 0) {
    *period = card.period;
    *periods = (unsigned)(card.buffer / card.period);
    int is_whole = card.rate == rate && card.buffer % card.period == 0 && *periods >= 2;
    int known = is_whole && seconds < CONFIRM ? was_dry(rate, *periods, (unsigned)*period) : -1;
    if (known >= 0) dry = known;
    else if (is_whole && card.buffer - card.period > reads_ahead(options->output)) dry = play(&card, NULL, 0, 0, &xruns, seconds) != 0;
    if (is_whole) note(rate, *periods, (unsigned)*period, dry);
  }
  close_card(&card);
  return !dry;
}

// Finds the smallest buffer that holds. If a period is long enough, longer ones are too, so this halves the range each time.
static int smallest(const struct options *options, unsigned rate, snd_pcm_uframes_t *best, unsigned *best_periods) {
  snd_pcm_uframes_t step = rate / 96000 > 2 ? rate / 96000 : 2, most = (snd_pcm_uframes_t)(LONGEST_PERIOD * rate);
  // Half a period until the next write, and what is in the buffer then.
  double least = INFINITY;
  for (unsigned wanted = 2; wanted <= 4; wanted++) {
    snd_pcm_uframes_t dry = 0, good = 0, next = isinf(least) ? rate / 700 / step * step : (snd_pcm_uframes_t)(least / (wanted - 0.5)) / step * step;
    int first = isinf(least);
    while (next > dry && next <= most && (!good || next < good)) {
      snd_pcm_uframes_t period = next;
      unsigned periods = wanted;
      int fine = holds(options, rate, &period, &periods, TRY);
      // The card can round up to a size which is not better.
      if (fine && period * (periods - 0.5) < least) {
        least = period * (periods - 0.5);
        *best = period;
        *best_periods = periods;
      }
      if (fine) good = next;
      else dry = next;
      if (!good && !first) break;
      next = good ? (dry + good) / 2 / step * step : dry * 2;
    }
  }
  if (isinf(least)) return 0;
  for (int i = 0; i < 8; i++) {
    snd_pcm_uframes_t period = *best;
    unsigned periods = *best_periods;
    if (holds(options, rate, &period, &periods, CONFIRM)) return 1;
    *best += step;
  }
  return 0;
}

static int find_best(const struct options *options, int one_rate) {
  static const unsigned usual[] = {44100, 48000, 96000, 192000, 384000};
  struct result best = {.latency = INFINITY};
  unsigned rates[5], count = 0, shortest = 0, most = 0;
  struct card card = {.rate = options->rate, .period = 1024, .buffer = 4096};
  snd_pcm_hw_params_t *hw;
  snd_pcm_hw_params_alloca(&hw);
  int error = open_pcm(&card.pcm, options->output, SND_PCM_STREAM_PLAYBACK);
  if (error < 0) return fail(options->output, error), FAILED;
  if ((error = snd_pcm_hw_params_any(card.pcm, hw)) >= 0) {
    snd_pcm_hw_params_set_rate_resample(card.pcm, hw, 0);
    printf("%s\n  sample rates     ", options->output);
    for (int i = 0; i < 5; i++) {
      int works = snd_pcm_hw_params_test_rate(card.pcm, hw, usual[i], 0) == 0;
      if (works) printf(" %u", usual[i]);
      if (works && !one_rate) rates[count++] = usual[i];
    }
    if (one_rate && snd_pcm_hw_params_test_rate(card.pcm, hw, options->rate, 0) == 0) rates[count++] = options->rate;
    if (snd_pcm_hw_params_get_period_time_min(hw, &shortest, NULL) >= 0) printf(" Hz\n  shortest period   %.3f ms\n", shortest / 1e3);
    else printf(" Hz\n");
    if (snd_pcm_hw_params_get_periods_min(hw, &shortest, NULL) >= 0 && snd_pcm_hw_params_get_periods_max(hw, &most, NULL) >= 0)
      printf("  periods           %u to %u\n", shortest, most);
    if (reads_ahead(options->output)) printf("  reads ahead       %lu samples, so more have to be left after a period\n", reads_ahead(options->output));
    printf("\n");
    fflush(stdout);
  }
  close_card(&card);
  if (!count) return fprintf(stderr, "the card supports none of the sample rates\n"), FAILED;
  fprintf(stderr, "Looks for the smallest buffer without an xrun at %u sample rate%s. Do not use the PC meanwhile.\n\n", count, count == 1 ? "" : "s");
  for (unsigned i = 0; i < count; i++) {
    snd_pcm_uframes_t period = 0;
    unsigned periods = 0;
    int found = smallest(options, rates[i], &period, &periods);
    if (isatty(STDERR_FILENO)) fprintf(stderr, "\r\33[K");
    if (!found) {
      printf("%u Hz: found no buffer without an xrun\n", rates[i]);
      continue;
    }
    struct result result = {.latency = INFINITY, .xruns = 1};
    for (int more = 0; more < 4 && result.xruns; more++) {
      result.latency = INFINITY;
      if (measure(options, rates[i], (unsigned)period, periods, &result)) break;
      period += period / 16 * 2 + 2;
    }
    if (!result.xruns && result.latency < best.latency) best = result;
  }
  print_tries();
  if (isinf(best.latency)) return FAILED;
  printf("\nBest: %lux%lu at %u Hz, %.2f ms%s\n", best.card.period, best.card.buffer / best.card.period, best.card.rate, best.latency,
         options->input ? "" : " without the DAC");
  printf("In the launcher: \"Sample rate\" %u, \"Period size\" %lu, \"Buffer\" %lu periods.\n", best.card.rate, best.card.period,
         best.card.buffer / best.card.period);
  printf("This is the limit when only clicks play. lazer has more to do: if it crackles in a map, use a longer period.\n");
  if (!options->input) printf("A higher rate can also make the DAC faster, which only a cable to an input can tell (-i).\n");
  return 0;
}

struct device {
  char name[32], text[160];
};

static int find_devices(struct device *devices, int most, snd_pcm_stream_t way) {
  int number = -1, count = 0;
  snd_ctl_card_info_t *card;
  snd_pcm_info_t *info;
  snd_ctl_card_info_alloca(&card);
  snd_pcm_info_alloca(&info);
  while (snd_card_next(&number) >= 0 && number >= 0) {
    char name[32];
    snd_ctl_t *control;
    snprintf(name, sizeof name, "hw:%d", number);
    if (snd_ctl_open(&control, name, 0) < 0) continue;
    snd_ctl_card_info(control, card);
    for (int device = -1; snd_ctl_pcm_next_device(control, &device) >= 0 && device >= 0;) {
      snd_pcm_info_set_device(info, (unsigned)device);
      snd_pcm_info_set_subdevice(info, 0);
      snd_pcm_info_set_stream(info, way);
      if (count == most || snd_ctl_pcm_info(control, info) < 0) continue;
      struct device *found = &devices[count++];
      snprintf(found->name, sizeof found->name, device ? "%.20s,%d" : "%.20s", snd_ctl_card_info_get_id(card), device);
      snprintf(found->text, sizeof found->text, "%.70s, %.70s", snd_ctl_card_info_get_name(card), snd_pcm_info_get_name(info));
    }
    snd_ctl_close(control);
  }
  return count;
}

static void list(FILE *to, const struct device *devices, int count, int numbers) {
  for (int i = 0; i < count; i++) {
    if (numbers) fprintf(to, "  %d)", i + 1);
    fprintf(to, "  %-12s %s\n", devices[i].name, devices[i].text);
  }
}

// Asks for a device. Returns NULL if none was picked.
static const char *ask(const char *question, snd_pcm_stream_t way) {
  static struct device all[2][32];
  struct device *devices = all[way == SND_PCM_STREAM_CAPTURE];
  char line[16];
  int count = find_devices(devices, 32, way);
  fprintf(stderr, "%s\n", question);
  list(stderr, devices, count, 1);
  for (;;) {
    fprintf(stderr, "> ");
    if (!fgets(line, sizeof line, stdin) || line[0] == '\n') return NULL;
    int picked = atoi(line);
    if (picked >= 1 && picked <= count) return devices[picked - 1].name;
  }
}

static int usage(int result) {
  FILE *to = result ? stderr : stdout;
  struct device devices[32];
  fprintf(to,
          "usage: osu-perf-sound-latency [-o CARD] [-i CARD] [-r RATE] [-n CLICKS] [-l DB] [BUFFER...]\n"
          "       osu-perf-sound-latency -b [-o CARD] [-i CARD] [-r RATE]\n"
          "\n"
          "Plays clicks and tells how long they take. Take off your headphones: they are loud.\n"
          "\n"
          "  -o CARD    the output to measure\n"
          "  -i CARD    an input with a cable from this output, to also measure the DAC\n"
          "  -b         find the best: the smallest buffer that works at each sample rate, or only at RATE\n"
          "  -r RATE    sample rate, default 44100\n"
          "  -n CLICKS  for each buffer, default 30 (10 with -b), about 0.5 s each\n"
          "  -l DB      volume, default -12\n"
          "  BUFFER     period size x periods, default 8x2 64x3\n"
          "\n"
          "Without -o, it asks for the cards.\n"
          "example: osu-perf-sound-latency -o DX1 -i Generic 8x2 64x3\n\noutputs:\n");
  list(to, devices, find_devices(devices, 32, SND_PCM_STREAM_PLAYBACK), 0);
  fprintf(to, "inputs:\n");
  list(to, devices, find_devices(devices, 32, SND_PCM_STREAM_CAPTURE), 0);
  return result;
}

// Cards can be given as "DX1", "3", "3,0" or like in ALSA.
static const char *full_name(const char *name, char *to, size_t size) {
  if (!name || strchr(name, ':')) return name;
  snprintf(to, size, "hw:%s", name);
  return to;
}

int main(int argc, char **argv) {
  struct options options = {.level = -12};
  char *end = "";
  int option, bad = 0;
  while ((option = getopt(argc, argv, "o:i:r:n:l:bh")) != -1) {
    end = "";
    if (option == 'h') return usage(0);
    if (option == 'b') options.best = 1;
    else if (option == 'o') options.output = optarg;
    else if (option == 'i') options.input = optarg;
    else if (option == 'r') options.rate = (unsigned)strtoul(optarg, &end, 10), bad |= options.rate < 8000 || options.rate > 768000;
    else if (option == 'n') options.clicks = (int)strtol(optarg, &end, 10), bad |= options.clicks < 1 || options.clicks > MOST_CLICKS;
    else if (option == 'l') options.level = strtod(optarg, &end), bad |= !(options.level >= -120 && options.level <= 0);
    else bad = 1;
    bad |= *end != 0;
  }
  int one_rate = options.rate != 0;
  if (!one_rate) options.rate = 44100;
  if (!options.clicks) options.clicks = options.best ? 10 : 30;
  if (options.best && argc > optind) bad = 1;
  static char *usual[] = {"8x2", "64x3"};
  char **buffers = argc > optind ? argv + optind : usual, names[2][64];
  int count = argc > optind ? argc - optind : 2;
  for (int i = 0; i < count; i++) {
    unsigned period, periods;
    char more;
    if (sscanf(buffers[i], "%ux%u%c", &period, &periods, &more) != 2 || !period || period > 65536 || periods < 2 || periods > 1024) {
      fprintf(stderr, "\"%s\" is no buffer: it has to look like 64x3\n\n", buffers[i]);
      return USAGE;
    }
  }
  if (bad) return usage(USAGE);
  if (!options.output) {
    if (!isatty(STDIN_FILENO)) return usage(USAGE);
    if (!(options.output = ask("Which output? The clicks are loud, so take off your headphones.", SND_PCM_STREAM_PLAYBACK))) return USAGE;
    if (!options.input) options.input = ask("Which input has the cable? Enter for none.", SND_PCM_STREAM_CAPTURE);
  }
  options.output = full_name(options.output, names[0], sizeof names[0]);
  options.input = full_name(options.input, names[1], sizeof names[1]);
  options.level = pow(10, options.level / 20);
  srand((unsigned)time(NULL));
  mlockall(MCL_CURRENT | MCL_FUTURE);
  if (!hurry()) fprintf(stderr, "No real-time priority, so other programs can disturb this. BASS in lazer does not get one here either:\n"
                              "your user needs the limit \"rtprio\" (see ulimit -r).\n");
  int result = 0;
  atexit(give_back);
  if (options.best) return find_best(&options, one_rate);
  for (int i = 0; i < count; i++) {
    unsigned period, periods;
    struct result unused;
    sscanf(buffers[i], "%ux%u", &period, &periods);
    result |= measure(&options, options.rate, period, periods, &unused);
  }
  printf("\nnext write: until the program writes again. In buffer: what plays before it.\n"
         "On its way: what the driver says it has taken from the buffer, but not played (only an estimate).\n");
  if (options.input)
    printf("The rest: the DAC, the cable and the input, which has a delay of its own. So compare the rows:\n"
           "the input is the same in all of them.\n");
  else
    printf("The DAC is not in it. Use a cable to an input and -i to measure it.\n");
  return result;
}
