# Measures the latency of a sound card, up to a cable from its output to an input.
{
  lib,
  stdenv,
  alsa-lib,
  card,
  pkg-config,
}:
stdenv.mkDerivation {
  pname = "osu-perf-sound-latency";
  version = "0.1.0";
  src = ../sound-latency/sound-latency.c;
  dontUnpack = true;
  strictDeps = true;
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ alsa-lib ];
  buildPhase = ''
    $CC -O2 -Wall -Wextra -Werror -DCARD_TOOL='"${lib.getExe card}"' $src -o osu-perf-sound-latency $(pkg-config --cflags --libs alsa) -lm -pthread
  '';
  installPhase = ''
    install -Dm755 osu-perf-sound-latency $out/bin/osu-perf-sound-latency
  '';
  meta.mainProgram = "osu-perf-sound-latency";
}
