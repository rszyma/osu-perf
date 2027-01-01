// Plays to the ALSA device "null" as BASS does, and checks what ALSAFORCE_TIMES says about it.
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static double now(void) {
    struct timespec time;
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (double)time.tv_sec * 1e3 + (double)time.tv_nsec / 1e6;
}

int main(void) {
    void *alsa = dlopen("libasound.so.2", RTLD_NOW);
    int (*open_pcm)(void **, const char *, int, int) = dlsym(alsa, "snd_pcm_open");
    int (*set_params)(void *, int, int, unsigned, unsigned, int, unsigned) = dlsym(alsa, "snd_pcm_set_params");
    long (*avail_update)(void *) = dlsym(alsa, "snd_pcm_avail_update");
    int (*mmap_begin)(void *, const void **, unsigned long *, unsigned long *) = dlsym(alsa, "snd_pcm_mmap_begin");
    long (*mmap_commit)(void *, unsigned long, unsigned long) = dlsym(alsa, "snd_pcm_mmap_commit");
    void *pcm;
    // Signed 16 bit, access by mmap, 2 channels.
    if (open_pcm(&pcm, "null", 0, 0) < 0 || set_params(pcm, 2, 0, 2, 48000, 0, 4000) < 0)
        return puts("cannot open the device"), 1;

    // Busy, then asleep, which is no CPU time.
    for (int asleep = 0; asleep < 2; asleep++) {
        const void *areas;
        unsigned long offset, frames = 64;
        avail_update(pcm);
        mmap_begin(pcm, &areas, &offset, &frames);
        if (asleep)
            usleep(5000);
        else
            for (double start = now(); now() - start < 5;)
                ;
        mmap_commit(pcm, offset, frames);
    }

    struct { char magic[8]; uint32_t version, pid, count, size; uint64_t written, unused[4]; } head;
    struct { uint64_t start; uint32_t took, cpu, room, frames; } write[2];
    FILE *file = fopen(getenv("ALSAFORCE_TIMES"), "r");
    if (!file || !fread(&head, sizeof head, 1, file) || fread(write, sizeof write[0], 2, file) != 2)
        return puts("no times"), 1;
    printf("%.8s, %lu writes, busy: %u ns with %u on the CPU, asleep: %u ns with %u on the CPU\n", head.magic,
           (unsigned long)head.written, write[0].took, write[0].cpu, write[1].took, write[1].cpu);
    int good = !memcmp(head.magic, "alsatime", 8) && head.pid == (uint32_t)getpid() && head.size == sizeof write[0]
        && head.written == 2 && write[0].took >= 5000000 && write[0].cpu > 1000000 && write[1].took >= 5000000
        && write[1].cpu < 1000000 && write[1].start > write[0].start && write[0].frames > 0 && write[0].room > 0;
    return !good;
}
