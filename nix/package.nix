# Fluster for Nix: `pkgs.callPackage ./nix/package.nix { }`.
#
# `server` is what the login page starts with, for people who run their own Fluxer server.
{
  pkgs,
  lib,
  callPackage,
  rustPlatform,
  runCommand,
  symlinkJoin,
  writeText,
  pkg-config,
  makeWrapper,
  librsvg,
  xdg-utils,
  ffmpeg-headless,
  poppler-utils,
  zstd,
  server ? null,
}:

let
  libraries = import ./libraries.nix pkgs;
  inherit (lib.importTOML ../Cargo.toml) package;

  # Both builds below need the same settings, or Cargo compiles the dependencies again.
  common = {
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

    # The tests would be compiled like a release too, which takes minutes. Run `cargo test` before a release.
    doCheck = false;
  };

  # The dependencies, compiled with an empty program. They're most of the work and rarely change, so Nix still has them
  # when only Fluster did. The version is left out, because a new one isn't a reason to compile them again.
  lockWithoutVersion =
    lib.replaceStrings
      [ "name = \"fluster\"\nversion = \"${package.version}\"" ]
      [ "name = \"fluster\"\nversion = \"0.0.0\"" ]
      (lib.readFile ../Cargo.lock);
  manifestWithoutVersion =
    lib.replaceStrings
      [ "\nversion = \"${package.version}\"\n" ]
      [ "\nversion = \"0.0.0\"\n" ]
      (lib.readFile ../Cargo.toml);

  dependencies = rustPlatform.buildRustPackage (
    common
    // {
      pname = "fluster-dependencies";
      version = "0";

      # The folder has to have the same name as the one of the real source.
      src = runCommand "source" { } ''
        mkdir -p $out/src
        cp ${writeText "Cargo.toml" manifestWithoutVersion} $out/Cargo.toml
        cp ${writeText "Cargo.lock" lockWithoutVersion} $out/Cargo.lock
        cp -r ${../vendor} $out/vendor
        echo 'fn main() {}' > $out/src/main.rs
      '';
      cargoLock.lockFileContents = lockWithoutVersion;

      installPhase = ''
        runHook preInstall
        # Everything but the empty program.
        find target \( -name 'fluster-*' -o -name 'fluster' -o -name 'fluster.d' \) -prune -exec rm -r {} +
        mkdir $out
        tar --create --file $out/target.tar --sort=name target
        runHook postInstall
      '';
      dontFixup = true;
    }
  );

  fluster = rustPlatform.buildRustPackage (
    common
    // {
      pname = "fluster";
      inherit (package) version;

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

      # Cargo compiles whatever is older than its source, and the sources were unpacked just now.
      preBuild = ''
        tar --extract --file ${dependencies}/target.tar
        touch now
        find target -exec touch --reference now {} +
        rm now
      '';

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
        # ffmpeg plays audio and video files, and poppler draws PDFs.
        wrapProgram $out/bin/fluster --suffix PATH : ${
          lib.makeBinPath [
            xdg-utils
            ffmpeg-headless
            poppler-utils
          ]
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
  );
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
