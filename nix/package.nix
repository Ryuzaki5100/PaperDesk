{ lib, rustPlatform, makeWrapper, curl, w3m, ffmpeg-headless, gh, librespot, spotify-player, stdenv, xvfb }:

rustPlatform.buildRustPackage {
  pname = "paperdesk";
  version = (lib.importTOML ../Cargo.toml).package.version;

  # only what the program is made of, so that a change to a text or a test does not mean a new build
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../flake.lock ../src ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  # the web as text, for terminals without pictures, ffmpeg for films and music, and what
  # GitHub and Spotify are asked with; on Linux a screen nobody sees, which makes web pages quick.
  # the machine's own come first
  postInstall = ''
    wrapProgram $out/bin/desk --suffix PATH : ${lib.makeBinPath [ curl w3m ffmpeg-headless gh librespot spotify-player ]}${lib.optionalString stdenv.hostPlatform.isLinux ":${xvfb}/bin"}
  '';

  meta = {
    description = "A small desktop that lives in a terminal";
    mainProgram = "desk";
    platforms = lib.platforms.unix;
  };
}
