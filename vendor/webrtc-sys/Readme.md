# webrtc-sys, with changes for Fluster

This is [webrtc-sys](https://github.com/livekit/rust-sdks) 0.3.23 by LiveKit, as it is on crates.io. The license is in
[LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). The tests, and the scripts that build WebRTC, are left out.

What is different in `src/apm.cpp`, which works on the sound of the microphone:

- There is a function that changes what it does while it runs. It also knows how much noise to remove, and really adjusts
  the volume. Before, the automatic volume only kept peaks from being cut off.

What is different in `src/vaapi/vaapi_h264_encoder_wrapper.cpp`, which encodes H.264 on AMD and Intel graphics cards:

- The rate control knows how many pictures there are per second. Before, it always assumed 30. With 60, there was twice
  the data that was asked for, so every second picture got thrown away. With 5, there was only a sixth of it.
- A new bitrate is used immediately, instead of with the next key frame.
- Buffers are destroyed after they are used. Before, an hour of 60 pictures per second needed almost 3 GB of memory.
- There is no filler data. Before, a screen where nothing moves needed the whole bitrate too.
