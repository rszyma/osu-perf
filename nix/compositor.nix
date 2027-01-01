# The launcher together with the patched niri, to run from a TTY console without a desktop.
{
  lib,
  writeShellApplication,
  writeText,
  brightnessctl,
  coreutils,
  foot,
  glibc,
  gnugrep,
  gnused,
  jq,
  wireplumber, # wpctl
  stdenv,
  util-linux,
  xwayland-satellite, # osu! on X11
  niri,
  osu-perf,
  # The flake with the Mesa for systems without /run/opengl-driver.
  flake,
}:
let
  config = builtins.readFile ../compositor/niri.kdl;
  include = "include optional=true";
  # The launcher switches to them for "Tearing". Before the config of the user, so that it can still turn it off.
  tearingKdl =
    name: value:
    writeText "niri-${name}.kdl" (
      lib.replaceStrings
        [ include ]
        [
          "window-rule {\n    allow-tearing ${value}\n}\n\n${include}"
        ]
        config
    );
  session = writeShellApplication {
    name = "osu-perf-session";
    runtimeInputs = [
      foot
      gnugrep
      jq
      niri
    ];
    text = ''
      OSU_PERF=${lib.getExe osu-perf}
    ''
    + builtins.readFile ../compositor/session.sh;
  };
in
writeShellApplication {
  name = "osu-perf-with-compositor";
  runtimeInputs = [
    brightnessctl
    coreutils
    foot
    gnugrep
    gnused
    niri
    osu-perf # for `osu-perf doctor` in another terminal
    util-linux # chrt
    wireplumber
    xwayland-satellite
  ];
  text = ''
    GLIBC=${glibc.version}
    GCC=${stdenv.cc.cc.version}
    NIRI_KDL=${../compositor/niri.kdl}
    NIRI_TEARING_KDL=${tearingKdl "tearing" "true"}
    NIRI_ADAPTIVE_VSYNC_KDL=${tearingKdl "adaptive-vsync" "\"adaptive-vsync\""}
    SELF_FLAKE=${lib.escapeShellArg flake}
    SESSION=${lib.getExe session}
  ''
  + builtins.readFile ../compositor/compositor.sh;
}
