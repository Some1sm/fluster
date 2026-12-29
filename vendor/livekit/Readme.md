# livekit, with a change for Fluster

This is [livekit](https://github.com/livekit/rust-sdks) 0.7.32 by LiveKit, as it is on crates.io. The license is in
[LICENSE](LICENSE). The tests are left out.

What is different:

- `create_sender` in `src/rtc_engine/rtc_session.rs` offers all codecs for a video, with the chosen one first. Before, it
  only offered the chosen one. A server only remembers the codecs of the first video in a connection, so all videos
  after it had to use the codec of the first one, no matter what was chosen for them.
- `TrackPublishOptions` has `stereo`, and `publish_track` tells the server about it. Without that, the server answers in
  a way that turns everything into mono.
- Sound is received in stereo (`create_anwser` in `src/rtc_engine/peer_transport.rs`). Before, everything was turned into
  mono.
- Videos start with up to 10 Mbit/s, or 70 % of what is allowed, with every codec (`start_faster` in
  `src/rtc_engine/peer_transport.rs`). Before, VP8 and H.264 started with 0.3 Mbit/s and needed minutes to look good.
