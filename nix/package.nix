{ lib, rustPlatform, makeWrapper, curl, w3m, ffmpeg-headless }:

rustPlatform.buildRustPackage {
  pname = "paperdesk";
  version = (lib.importTOML ../Cargo.toml).package.version;

  # only what the program is made of, so that a change to a text or a test does not mean a new build
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../src ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  # the web as text, for terminals without pictures, and ffmpeg for films; the machine's own come first
  postInstall = ''
    wrapProgram $out/bin/desk --suffix PATH : ${lib.makeBinPath [ curl w3m ffmpeg-headless ]}
  '';

  meta = {
    description = "A small desktop that lives in a terminal";
    mainProgram = "desk";
    platforms = lib.platforms.unix;
  };
}
