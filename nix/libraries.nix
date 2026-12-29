# What Fluster links to, or loads while it runs.
pkgs: with pkgs; [
  # Windows, drawing and text
  fontconfig
  libGL
  libx11
  libxcb
  libxcursor
  libxi
  libxkbcommon
  libxrandr
  wayland

  # Calls: sound, screen sharing, and video encoding on the graphics card
  alsa-lib
  glib
  libdrm
  libgbm
  libva
  libxcomposite
  libxdamage
  libxext
  libxfixes
  livekit-libwebrtc
  pipewire
]
