# Fluster for Nix: `pkgs.callPackage ./nix/package.nix { }`.
#
# `server` is what the login page starts with, for people who run their own Fluxer server.
{
  pkgs,
  lib,
  callPackage,
  rustPlatform,
  symlinkJoin,
  pkg-config,
  makeWrapper,
  librsvg,
  xdg-utils,
  zstd,
  server ? null,
}:

let
  libraries = import ./libraries.nix pkgs;
  fluster = rustPlatform.buildRustPackage {
    pname = "fluster";
    version = (lib.importTOML ../Cargo.toml).package.version;

    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../assets/fonts
        ../assets/images
        ../assets/fluster-logo-square.svg
        ../assets/fluster.desktop
        ../locales
        ../src
        ../vendor
      ];
    };

    cargoLock.lockFile = ../Cargo.lock;

    # Calls use the WebRTC library from nixpkgs. Otherwise the build would download one.
    inherit (callPackage ./webrtc.nix { }) env;

    nativeBuildInputs = [
      pkg-config
      rustPlatform.bindgenHook
      makeWrapper
      librsvg
    ];
    # The build script of `webrtc-sys` unpacks archives, and nixpkgs tells its zstd to look for the system's one.
    buildInputs = libraries ++ [ zstd ];

    postInstall = ''
      install -Dm644 assets/fluster.desktop -t $out/share/applications
      install -Dm644 assets/fluster-logo-square.svg $out/share/icons/hicolor/scalable/apps/fluster.svg
      # Not every desktop draws SVGs, and some only look for these.
      for size in 16 24 32 48 64 128 256 512; do
        folder=$out/share/icons/hicolor/''${size}x$size/apps
        mkdir -p $folder
        rsvg-convert --width $size --height $size assets/fluster-logo-square.svg --output $folder/fluster.png
      done
    '';

    # Many of the libraries are loaded while it runs, so nothing in the binary refers to them. Links open with xdg-open.
    postFixup = ''
      patchelf --add-rpath ${lib.makeLibraryPath libraries} $out/bin/fluster
      wrapProgram $out/bin/fluster --suffix PATH : ${lib.makeBinPath [ xdg-utils ]}
    '';

    meta = {
      description = "Native desktop client for Fluxer";
      homepage = "https://github.com/Some1sm/fluster";
      license = lib.licenses.agpl3Plus;
      mainProgram = "fluster";
      platforms = lib.platforms.linux;
    };
  };
in
if server == null then
  fluster
else
  # Around the finished program, so that choosing a server doesn't compile everything again.
  symlinkJoin {
    inherit (fluster) name version meta;
    paths = [ fluster ];
    nativeBuildInputs = [ makeWrapper ];
    postBuild = ''
      wrapProgram $out/bin/fluster --set-default FLUSTER_SERVER ${lib.escapeShellArg server}
    '';
  }
