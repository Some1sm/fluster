{
  pkgs ? import <nixpkgs> { },
}:
let
  libs = with pkgs; [
    wayland
    libxkbcommon
    libGL
    fontconfig
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
  ];
in
pkgs.mkShell {
  nativeBuildInputs = with pkgs; [
    cargo
    rustc
    clippy
    rustfmt
    pkg-config
  ];
  buildInputs = libs;
  LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath libs;
}
