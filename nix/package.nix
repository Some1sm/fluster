# Fluster for Nix: `pkgs.callPackage ./nix/package.nix { }`.
#
# `server` is what the login page starts with, for people who run their own Fluxer server.
{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  copyDesktopItems,
  makeDesktopItem,
  fontconfig,
  libGL,
  libxkbcommon,
  wayland,
  libx11,
  libxcb,
  libxcursor,
  libxi,
  libxrandr,
  xdg-utils,
  server ? null,
}:

let
  # winit and glutin load these while running, so nothing in the binary refers to them.
  loadedLibraries = [
    libGL
    libxkbcommon
    wayland
    libx11
    libxcb
    libxcursor
    libxi
    libxrandr
  ];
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

  nativeBuildInputs = [
    pkg-config
    makeWrapper
    copyDesktopItems
  ];
  buildInputs = [ fontconfig ];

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

  # Links open with xdg-open.
  postFixup = ''
    patchelf --add-rpath ${lib.makeLibraryPath loadedLibraries} $out/bin/fluster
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
