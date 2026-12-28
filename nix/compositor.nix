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
  tearing ? false, # needs a niri with the window rule allow-tearing
}:
let
  config = builtins.readFile ../compositor/niri.kdl;
  include = "include optional=true";
  # Before the config of the user, so that it can still turn it off.
  tearingConfig =
    lib.replaceStrings
      [ include ]
      [
        "window-rule {\n    allow-tearing true\n}\n\n${include}"
      ]
      config;
  niriKdl = if tearing then writeText "niri-tearing.kdl" tearingConfig else ../compositor/niri.kdl;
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
    NIRI_KDL=${niriKdl}
    SELF_FLAKE=${lib.escapeShellArg flake}
    SESSION=${lib.getExe session}
  ''
  + builtins.readFile ../compositor/compositor.sh;
}
