{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    nixpkgs-mesa-pin.url = "github:NixOS/nixpkgs/0239e8531fa85b5e6c75eb4bac462c20a9aae230"; # (2026-12-01) Pin mesa so it doesn't get rebuilt that often.

    alsaforce.url = "github:rszyma/alsaforce";
    alsaforce.inputs.nixpkgs.follows = "nixpkgs";

    # The releases which the patches in nix/osu-lazer-source-patched/patches are for.
    osu.url = "github:ppy/osu/2026.1223.1-lazer";
    osu.flake = false;

    osu-framework.url = "github:ppy/osu-framework/2026.1222.0";
    osu-framework.flake = false;

    lazer-tracking.url = "github:rszyma/lazer-tracking";
    lazer-tracking.inputs.nixpkgs.follows = "nixpkgs";

    # Composites late, and reports its deadline and the times of its frames.
    niri.url = "github:rszyma/niri?ref=low-latency";
    niri.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    inputs@{ self, ... }:
    let
      system = "x86_64-linux";
      pkgs = import inputs.nixpkgs {
        inherit system;
        config.allowUnfreePredicate = pkg: inputs.nixpkgs.lib.getName pkg == "osu-lazer";
      };
      # The glibc and the gcc of the nixpkgs in flake.lock, or null when another one is used instead.
      lockedVersions =
        let
          lock = (builtins.fromJSON (builtins.readFile ./flake.lock)).nodes;
          isLocked = inputs.nixpkgs.narHash == lock.${lock.root.inputs.nixpkgs}.locked.narHash;
        in
        if isLocked then
          {
            glibc = pkgs.glibc.version;
            gcc = pkgs.stdenv.cc.cc.version;
          }
        else
          null;
      # The launcher can build a local clone instead, which has the patches it needs as commits.
      lazerSources =
        kinds:
        let
          lock = (builtins.fromJSON (builtins.readFile ./flake.lock)).nodes;
          patchDirs =
            name:
            inputs.nixpkgs.lib.optionals (
              inputs.${name}.narHash == lock.${lock.root.inputs.${name}}.locked.narHash
            ) (map (kind: ./nix/osu-lazer-source-patched/patches + "/${name}/${kind}") kinds);
        in
        {
          osuSrc = inputs.osu;
          osuPatchDirs = patchDirs "osu";
          osuFrameworkSrc = inputs.osu-framework;
          osuFrameworkPatchDirs = patchDirs "osu-framework";
        };
      # Mesa from the pinned nixpkgs with the picked fixes:
      # mesa-fix-<trim-scanout-vram|trim-scanout|trim-vram|…|none>. "none" is stock Mesa of the same version, the
      # baseline to measure the fixes against. Each takes 5 to 20 minutes to compile.
      mesaFixes =
        let
          inherit (inputs.nixpkgs) lib;
          inherit (inputs.nixpkgs-mesa-pin.legacyPackages.${system}) mesa;
          onOff = [
            true
            false
          ];
          name =
            args:
            lib.concatStringsSep "-" (
              lib.optional args.trimFix "trim"
              ++ lib.optional args.scanoutFix "scanout"
              ++ lib.optional args.vramFix "vram"
              ++ lib.optional (!lib.elem true (lib.attrValues args)) "none"
            );
        in
        lib.listToAttrs (
          map
            (
              args:
              lib.nameValuePair "mesa-fix-${name args}" (
                pkgs.callPackage ./nix/mesa-with-fix/package.nix ({ inherit mesa; } // args)
              )
            )
            (
              lib.cartesianProduct {
                trimFix = onOff;
                scanoutFix = onOff;
                vramFix = onOff;
              }
            )
        );
      launcherFor = system: rec {
        default = launcher;

        # The launcher: picks how to build osu and its latency settings on one screen, then
        # builds osu from the parts below (with the system's nix) and runs it.
        # `osu-perf doctor` checks the system and a running osu instead.
        osu-perf = inputs.nixpkgs.legacyPackages.${system}.callPackage ./nix/osu-perf.nix {
          alsaforce = inputs.alsaforce.packages.${system}.alsaforce.overrideAttrs (old: {
            # The source is only its directory "src".
            patchFlags = [ "-p2" ];
            patches = old.patches or [ ] ++ [ ./nix/alsaforce/times.patch ];
          });
          flake = "path:${self}";
          inherit lockedVersions;
        };
        launcher = osu-perf;
        doctor = osu-perf.doctor;
        # Only built when they are needed, for `osu-perf live` and `osu-perf doctor --watch`.
        inherit (osu-perf) live;
        inherit (inputs.nixpkgs.legacyPackages.${system}) bpftrace;
        sound-latency = inputs.nixpkgs.legacyPackages.${system}.callPackage ./nix/sound-latency.nix {
          inherit (osu-perf) card;
        };
      };
    in
    {
      # Only for `osu-perf doctor`, for example on a Raspberry Pi: osu itself is built for x86_64 only.
      packages.aarch64-linux = launcherFor "aarch64-linux";

      packages.${system} =
        launcherFor system
        // {
          # The launcher in the patched niri, to run from a TTY console. niri compiles in some minutes.
          tty = pkgs.callPackage ./nix/compositor.nix {
            inherit (inputs.niri.packages.${system}) niri;
            inherit (self.packages.${system}) osu-perf;
            flake = "path:${self}";
          };

          # The patched niri alone, with the config of the user, for use as a desktop.
          inherit (inputs.niri.packages.${system}) niri;

          # osu!lazer built from the osu and osu-framework releases with the latency patches.
          # No online functionality due to build from source. Compiles in 1-2 minutes.
          osu-source = pkgs.callPackage ./nix/osu-lazer-source-patched/package.nix (lazerSources [
            "frame-log"
            "perf"
          ]);
          # The same without the latency patches: it only tells the live view about its frames.
          osu-frame-log = pkgs.callPackage ./nix/osu-lazer-source-patched/package.nix (
            lazerSources [ "frame-log" ]
            // {
              buildKind = "frame-log";
              largeGen0 = false;
            }
          );
          # The stock release, for comparison.
          osu-release = inputs.lazer-tracking.packages.${system}.lazer;
          osu-tachyon = inputs.lazer-tracking.packages.${system}.tachyon;

          # The graphics driver for systems without /run/opengl-driver, which is all but NixOS.
          inherit (pkgs) mesa;
        }
        // mesaFixes;

      checks.${system} = {
        menu =
          pkgs.runCommand "osu-perf-menu-test"
            {
              nativeBuildInputs = [
                (pkgs.python3.withPackages (p: [ p.pyte ]))
                pkgs.gitMinimal
              ];
            }
            ''
              python3 ${./tests/menu.py} ${self.packages.${system}.osu-perf}/bin/osu-perf | tee $out
            '';

        live = self.packages.${system}.live.overrideAttrs { doCheck = true; };

        # What alsaforce measures for the live view, with the ALSA device "null".
        alsaforce = pkgs.runCommandCC "osu-perf-alsaforce-test" { } ''
          $CC -Wall -Wextra ${./tests/alsaforce-times.c} -o times -ldl
          export LD_LIBRARY_PATH=${pkgs.alsa-lib}/lib ALSAFORCE_TIMES=$PWD/file
          ${self.packages.${system}.osu-perf.alsaforce}/bin/alsaforce -- ./times | tee $out
        '';

        # The checks of the doctor on made-up systems, and that the packaged one starts.
        doctor = pkgs.runCommand "osu-perf-doctor-test" { nativeBuildInputs = [ pkgs.python3 ]; } ''
          python3 -B ${./tests/doctor.py} ${./doctor/doctor.py}
          ${self.packages.${system}.doctor}/bin/osu-perf-doctor --json >$out
          python3 -m json.tool $out
          ! python3 -B ${./doctor/doctor.py} --live 2>error
          grep -q 'needs programs which come with Nix' error
          grep -q 'osu-perf-tools -- live$' error
        '';

        # The numbers in the docs, such as the count of checks and the default buffer.
        docs = pkgs.runCommand "osu-perf-docs-test" { nativeBuildInputs = [ pkgs.python3 ]; } ''
          python3 -B ${./tests/docs.py} ${self} 2>&1 | tee $out
        '';

        # In a VM with an emulated sound card.
        card = pkgs.testers.runNixOSTest (
          import ./tests/card.nix { inherit (self.packages.${system}) osu-perf sound-latency; }
        );

        # In a VM with a virtual cable between two sound cards.
        sound-latency = pkgs.testers.runNixOSTest (
          import ./tests/sound-latency.nix { inherit (self.packages.${system}) sound-latency; }
        );

        # In a VM with emulated USB devices.
        usb-speed = pkgs.testers.runNixOSTest (
          import ./tests/usb-speed.nix {
            inherit pkgs;
            doctor = ./doctor/doctor.py;
          }
        );

        # The links between the README and the docs, with their #headings and pictures. Links to
        # other sites are not checked, as a build has no network.
        links =
          pkgs.runCommand "osu-perf-links-test"
            {
              nativeBuildInputs = [
                pkgs.lychee
                pkgs.cacert # lychee does not start without certificates
              ];
            }
            ''
              cd ${self}
              lychee --offline --include-fragments --no-progress README.md docs/*.md | tee $out
            '';
      };
    };
}
