# Fluster for Nix: `pkgs.callPackage ./nix/package.nix { }`.
#
# `server` is what the login page starts with, for people who run their own Fluxer server.
{
  pkgs,
  lib,
  callPackage,
  rustPlatform,
  pkg-config,
  makeWrapper,
  copyDesktopItems,
  makeDesktopItem,
  xdg-utils,
  zstd,
  server ? null,
}:

let
  libraries = import ./libraries.nix pkgs;
in
rustPlatform.buildRustPackage {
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
      ../locales
      ../src
    ];
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
    outputHashes = {
      "uing-0.1.0" = "sha256-vyMKOOO0STZER8yO4Y2IbCDZhi6hwd1fdyohm3Xo008=";
    };
  };

  # Calls use the WebRTC library from nixpkgs. Otherwise the build would download one.
  inherit (callPackage ./webrtc.nix { }) env;

  nativeBuildInputs = [
    pkg-config
    rustPlatform.bindgenHook
    makeWrapper
    copyDesktopItems
  ];
  # The build script of `webrtc-sys` unpacks archives, and nixpkgs tells its zstd to look for the system's one.
  buildInputs = libraries ++ [ zstd ];

  desktopItems = [
    (makeDesktopItem {
      name = "fluster";
      desktopName = "Fluster";
      genericName = "Fluxer client";
      comment = "Lightweight chat client for Fluxer";
      exec = "fluster";
      icon = "fluster";
      categories = [
        "Network"
        "InstantMessaging"
      ];
      startupWMClass = "fluster";
    })
  ];

  postInstall = ''
    install -Dm644 assets/fluster-logo-square.svg $out/share/icons/hicolor/scalable/apps/fluster.svg
  '';

  # Many of the libraries are loaded while it runs, so nothing in the binary refers to them. Links open with xdg-open.
  postFixup = ''
    patchelf --add-rpath ${lib.makeLibraryPath libraries} $out/bin/fluster
    wrapProgram $out/bin/fluster \
      --suffix PATH : ${lib.makeBinPath [ xdg-utils ]} ${
        lib.optionalString (server != null) "--set-default FLUSTER_SERVER ${lib.escapeShellArg server}"
      }
  '';

  meta = {
    description = "Native desktop client for Fluxer";
    homepage = "https://github.com/Some1sm/fluster";
    license = lib.licenses.agpl3Plus;
    mainProgram = "fluster";
    platforms = lib.platforms.linux;
  };
}
