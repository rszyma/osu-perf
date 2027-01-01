# osu-lazer built from osu and osu-framework sources, with the patches in patches/. Adapted from nixpkgs' osu-lazer.
#
# It carries the version of the release it is based on, so osu treats it as a deployed build
# (no "development build" banner). Crash reports to ppy stay off, as the code differs from that
# release. The server does not know its executable hash, so it does not request score
# submission or connect to the realtime servers (spectating, multiplayer, online presence).
# OSU_DISABLE_SCORE_SUBMISSION=0 and OSU_DISABLE_REALTIME=0 try anyway.
# It uses the same data directory as the release.
{
  lib,
  buildDotnetModule,
  dotnetCorePackages,
  runCommand,
  makeWrapper,
  alsa-lib,
  icu,
  krb5,
  lttng-ust,
  numactl,
  openssl,
  libglvnd,
  libxkbcommon,
  libdecor,
  wayland,
  libx11,
  libxext,
  libxcursor,
  libxi,
  libxfixes,
  libxrandr,
  libxscrnsaver,
  libxrender,
  udev,
  vulkan-loader,
  osuSrc,
  osuFrameworkSrc,
  # Directories of patches, applied in order. Empty for a source which already has them.
  osuPatchDirs ? [ ],
  osuFrameworkPatchDirs ? [ ],
  nativeWayland ? true,
  # The end of the version, which tells the launcher and the doctor the builds apart.
  buildKind ? "source",
  # Off to have the garbage collections of the release.
  largeGen0 ? true,
  # The osu release which osuSrc is based on.
  osuVersion ? "2026.1223.1",
}:

let
  dotnet-sdk = dotnetCorePackages.sdk_10_0;
  patchesIn = lib.concatMap (
    dir: map (file: dir + "/${file}") (lib.attrNames (builtins.readDir dir))
  );
  osuPatches = patchesIn osuPatchDirs;
  osuFrameworkPatches = patchesIn osuFrameworkPatchDirs;
  commitOf =
    src: patches:
    # A patch starts with "From <commit>".
    if patches != [ ] then
      lib.substring 5 10 (lib.readFile (lib.last patches))
    else if src ? rev then
      lib.substring 0 10 src.rev
    else if src ? dirtyRev then
      "${lib.substring 0 10 src.dirtyRev} with local changes"
    else
      "of an unknown commit";
in
buildDotnetModule (finalAttrs: {
  pname = "osu-lazer";
  version = "${osuVersion}-${buildKind}";

  # osu.Game references the framework project instead of its NuGet package.
  src = runCommand "osu-with-framework-src" { } ''
    mkdir $out
    cp -r ${osuSrc} $out/osu
    cp -r ${osuFrameworkSrc} $out/osu-framework
  '';

  patches = osuPatches ++ osuFrameworkPatches;

  # The sources have CRLF line endings, the patches LF.
  prePatch = ''
    chmod -R u+w .
    for patch in $patches; do
      sed -n 's|^--- a/||p' "$patch"
    done | sort -u | while read -r file; do
      if [ -e "$file" ]; then sed -i 's/\r$//' "$file"; fi
    done
  '';

  postPatch = ''
    sed -i -E 's|<PackageReference Include="ppy.osu.Framework" Version="[^"]*" */>|<ProjectReference Include="../../osu-framework/osu.Framework/osu.Framework.csproj"/>|' \
      osu/osu.Game/osu.Game.csproj
    grep -q 'osu.Framework.csproj' osu/osu.Game/osu.Game.csproj

    # The server rejects score tokens for an unknown executable hash, and osu posts a notification
    # for that in each play. Skip the request, as osu does for locally modified beatmaps.
    substituteInPlace osu/osu.Game/Screens/Play/SoloPlayer.cs \
      --replace-fail 'if (beatmapId <= 0)' \
                     'if (beatmapId <= 0 || System.Environment.GetEnvironmentVariable("OSU_DISABLE_SCORE_SUBMISSION") == "1")'

    # The realtime servers (spectator, multiplayer, metadata) reject an unknown executable hash too,
    # and osu posts "Realtime online functionality is not supported" for each rejected call.
    # Do not connect to them, as for an API without realtime support.
    substituteInPlace osu/osu.Game/Online/API/APIAccess.cs \
      --replace-fail 'new HubClientConnector(clientName, endpoint, this, versionHash);' \
                     'System.Environment.GetEnvironmentVariable("OSU_DISABLE_REALTIME") == "1" ? null : new HubClientConnector(clientName, endpoint, this, versionHash);'
  '';

  projectFile = "osu/osu.Desktop/osu.Desktop.csproj";
  # deps.json keeps the packages of earlier osu and framework commits too, so that the launcher
  # can still build those to compare.
  # Without the packs the SDK brings itself: with an SDK of osu's runtime version (10.0.16),
  # listing them again fails in configureNuget ("File exists").
  nugetDeps =
    let
      key = p: lib.toLower "${p.pname}/${p.version}";
      fromSdk = map key dotnet-sdk.packages;
    in
    builtins.toFile "deps.json" (
      builtins.toJSON (lib.filter (dep: !lib.elem (key dep) fromSdk) (lib.importJSON ./deps.json))
    );

  inherit dotnet-sdk;

  # Like the release: self-contained, with the .NET runtime version of osu 2026.1223.1.
  selfContainedBuild = true;
  dotnetFlags = [
    "-p:RuntimeFrameworkVersion=10.0.16"
    # Compile ahead of time. Else .NET compiles each function when it first runs, also during the
    # first map after a start.
    "-p:PublishReadyToRun=true"
    "-p:Version=${osuVersion}"
    # osu shows this up to the "+".
    "-p:InformationalVersion=${osuVersion}-lazer+${buildKind}"
  ];

  nativeBuildInputs = [ makeWrapper ];

  # The bundled SDL3 (ppy's build, as in the release) loads the display libraries at runtime.
  runtimeDeps = [
    alsa-lib
    icu
    krb5
    lttng-ust
    numactl
    openssl
    libglvnd
    libxkbcommon
    libdecor
    wayland
    libx11
    libxext
    libxcursor
    libxi
    libxfixes
    libxrandr
    libxscrnsaver
    libxrender
    udev
    vulkan-loader
  ];

  executables = [ "osu!" ];

  # A gen0 budget of 512 MB, so that the garbage made during gameplay (0.5 to 1.2 MB/s)
  # does not cause gen0 collections, each a pause of all threads (up to 45 ms), within most maps.
  # .NET limits the budget to half a segment, which is 256 MB by default.
  postFixup = ''
    wrapProgram $out/bin/osu! \
      ${lib.optionalString nativeWayland "--set-default SDL_VIDEODRIVER wayland"} \
      --set OSU_PERF_BUILD "osu ${commitOf osuSrc osuPatches}, osu-framework ${commitOf osuFrameworkSrc osuFrameworkPatches}" \
      --set OSU_EXTERNAL_UPDATE_PROVIDER 1 \
      --set OSU_DISABLE_ERROR_REPORTING 1 \
      --set-default OSU_DISABLE_SCORE_SUBMISSION 1 \
      ${lib.optionalString largeGen0 "--set-default DOTNET_GCgen0size 0x20000000 --set-default DOTNET_GCSegmentSize 0x40000000"} \
      --set-default OSU_DISABLE_REALTIME 1
    ln -s osu! $out/bin/osu-lazer
  '';

  meta = {
    description = "osu-lazer built from osu and osu-framework sources";
    homepage = "https://osu.ppy.sh";
    license = with lib.licenses; [
      mit
      cc-by-nc-40
      unfreeRedistributable # osu-framework contains libbass.so in repository
    ];
    mainProgram = "osu-lazer";
    platforms = [ "x86_64-linux" ];
  };
})
