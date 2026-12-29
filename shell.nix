{
  pkgs ? import <nixpkgs> { },
}:
let
  libs = import ./nix/libraries.nix pkgs;
in
pkgs.mkShell (
  {
    nativeBuildInputs = with pkgs; [
      cargo
      rustc
      clippy
      rustfmt
      pkg-config
      rustPlatform.bindgenHook
    ];
    buildInputs = libs;
    LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath libs;
  }
  // (pkgs.callPackage ./nix/webrtc.nix { }).env
)
