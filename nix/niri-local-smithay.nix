# niri with Smithay from a local clone instead of the URL in its Cargo.toml.
{
  lib,
  rustPlatform,
  niri,
  lockFile,
  smithay,
}:
let
  url = "https://github.com/rszyma/smithay";
in
niri.overrideAttrs (old: {
  cargoDeps = rustPlatform.importCargoLock {
    lockFileContents = lib.replaceStrings [ url ] [ smithay ] (builtins.readFile lockFile);
    allowBuiltinFetchGit = true;
  };
  postPatch = old.postPatch + ''
    substituteInPlace Cargo.toml Cargo.lock --replace-fail ${url} ${smithay}
  '';
})
