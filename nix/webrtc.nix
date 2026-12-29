# The WebRTC library from nixpkgs, in the shape that the build script of the `webrtc-sys` crate wants: a static
# library with its headers next to it. The one from nixpkgs is shared, so the static one here is empty and
# `RUSTFLAGS` links the real one.
{
  lib,
  runCommand,
  binutils-unwrapped,
  glib,
  livekit-libwebrtc,
}:

let
  webrtc = runCommand "webrtc-for-cargo" { } ''
    mkdir -p $out/lib
    ln -s ${livekit-libwebrtc.dev}/{include,webrtc.ninja,desktop_capture.ninja} $out/
    ${lib.getExe' binutils-unwrapped "ar"} rc $out/lib/libwebrtc.a
  '';
in
{
  env = {
    LK_CUSTOM_WEBRTC = "${webrtc}";
    CXXFLAGS = "-I${lib.getDev glib}/include/glib-2.0 -I${lib.getLib glib}/lib/glib-2.0/include";
    RUSTFLAGS = "-C link-arg=${lib.getLib livekit-libwebrtc}/lib/libwebrtc.so";
  };
}
