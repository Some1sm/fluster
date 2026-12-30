<p align="center">
  <h1 align="center">Fluster</h1>
  <p align="center">
    <img width="256" height="256" src="assets/fluster-logo.svg">
  </p>
  <div align="center">

Native, lightweight desktop client for [Fluxer](https://fluxer.app).
  </div>
</p>

![Screenshot of Fluster](/assets/images/fluster-screenshot.png)

This is a fork of [Speykious/fluster](https://github.com/Speykious/fluster). Speykious made the look, the
login screen, the widgets and [uing](https://git.speykious.dev/Speykious/uing), the GUI framework that it all
runs on. This fork adds what was missing to use it as a chat client. Copies of uing and of two LiveKit libraries, with
small changes, are in [vendor](vendor). Each one has a Readme.md that says what is different.

> [!IMPORTANT]
> The original is made by a human, without any AI. **This fork is not**: the networking, the chat screens and
> the tests that it adds were written with an AI agent (Claude). Please don't send code from here to the
> original project, and don't report problems of this fork there.

## What works

- Signing in with a password, with an authenticator code, or through the browser (use this one if your account
  has a passkey). The session is remembered.
- Any Fluxer server: the official one and self-hosted ones.
- Communities, channels and direct messages, with unread marks and mention counts, in your own order.
- Reading and writing messages: history, replies, edits, deleting, reactions, typing indicators.
- **Threads**: the button at the top right lists those of a channel, also older ones, and makes a new one. To start one
  about a message, point at the message. The ones that you're in are below their channel on the left.
- **A chat in every voice channel**, next to the call. The button at the top right hides it, and gets a color when there's
  something new.
- **Formatting**: select text and choose code, bold, italic and more, see [below](#formatting).
- **Who is there**: the members of a community, next to the chat. The button at the top right hides them.
- **Selecting text** in the chat with the mouse, over several messages too, and copying it with Ctrl+C. A double click
  selects a word.
- **A right click on a message**: react, copy what you selected, the text, the picture, the code or the link in it, reply, start a
  thread, mark everything from there as unread, pin it, copy a link to it, edit it, or delete it.
- **A right click on someone**, anywhere: make their voice or their shared screen louder or quieter, mute them only for
  yourself, hide their camera, write to them, send or answer a friend request, or block them. With the permission for it,
  also: move them to another channel, mute or deafen them for everyone, take them out of the call, time out, kick, ban, and
  change their roles and what they may do in a channel.
- **Poke** someone, also with a right click. They get a direct message that starts with `🔔 **[POKE]**`. Fluster plays a loud
  sound for it and keeps it on the screen, and other clients just show the message. You can poke the same person every 10
  seconds, and pokes can be turned off in the settings.
- **A right click on a channel**: details, invite people with a link (for one person or for everyone, for a day, a week or
  forever) or by sending it to a friend, notifications (all messages, only mentions, nothing, or muted for a while), copy
  the link, and edit, permissions per role and delete if you may. Threads can be joined, left and muted there.
- **Details of a channel**, next to it: the topic, who is in the call, the voice quality and more. In voice channels,
  details and chat are two tabs in the same place.
- **Voice and video**: voice channels, and calls in direct messages and groups with ringing. With your camera,
  screen sharing with sound, and watching what others share, also in fullscreen, all end-to-end encrypted if the server wants that.
- **Sending files**: with the paperclip, by pasting files or a picture, or by dropping them on the window.
- **Files of a channel**, with folders, next to the chat: the folder button at the top right. See [below](#files).
- **Looking at files** without saving them first: pictures, videos, sound, PDFs, text, Markdown and code with colors. In
  pictures, the mouse wheel or a click zooms, and the arrow keys go to the next one of the channel. This also works for links
  to pictures and videos. Videos of websites like YouTube open in the browser.
- **Copying a picture**: right-click it, or open it and press <kbd>Ctrl</kbd>+<kbd>C</kbd>. It's copied in full size.
- **Saving a picture or a video**: point at it and press the button in its corner.
- **Uploads and downloads** with their speed, in the bar at the bottom. They can be paused, stopped, tried again and limited
  to a speed.
- **Ctrl+K** goes to any channel, person or file: type a part of the name.
- **An inbox** at the top left: what you haven't read, messages that you saved for later, and where someone mentioned you.
- **Seeing the chat and the call at the same time**, side by side.
- **Desktop notifications** for messages, pokes and calls, with the picture of who it is. You can write an answer, mark the
  channel as read or mute it for an hour right there, and answer or decline calls. They follow the notification settings of
  your account, and the *Do not disturb* of your desktop.
- **An icon in the tray** with the number of messages for you. Its lines turn blue while others hear you speak. A right click on it mutes the microphone, turns all sound
  off, leaves the call or quits. Closing the window keeps Fluster running there, see [below](#start-and-tray).
- **Your login in KWallet**, GNOME Keyring or whatever else your desktop has for passwords, see [below](#your-login).
- **How good the connection is**: ping, lost packets, jitter and speed of the call. Click the line below *In a call*.
- **Sounds** for messages, mentions, pokes, calls, people who join or leave your call, and your microphone. Each one can be
  turned off, made louder or quieter, or replaced with a file of yours (WAV, MP3, OGG, FLAC and more).
- **Search**, in one channel or in a whole community, and jumping to what you found.
- **Settings**, behind the gear at the bottom left: your status, which microphone, speakers and camera to use and
  how loud, codec, resolution, frame rate and bitrate for screen sharing, what notifications show, and the zoom.
- **Keys for calls**: mute yourself, turn off all sound and more, also from other windows. See [below](#keys).
- **Sound settings**: push to talk, voice activation with a live meter, noise removal, and more.
  See [below](#sound).
- **Bots**, also in the settings: make a bot, get its token, add it to a community, and write the settings file for a
  music bot. See [below](#setting-up-a-music-bot).
- Pictures, embeds, links, mentions, code blocks and spoilers.
- Joining a community with an invite link.
- Reconnecting by itself.

## What doesn't work yet

- Stages. In forums you can read posts and answer them, but new posts have to be made on the website.
- Private threads can't be made, older private ones aren't listed, and there's no list of who is in a thread.
- Custom emoji are shown by their name.
- Of Mermaid's diagrams, only flowcharts are drawn. Others are shown as they were typed.
- Making an account, changing your name, picture or password, and making channels and roles happen on the website.
- Invites can't be tied to a role, because Fluxer's servers don't have that.

Calls:

- They need a server that uses LiveKit. Fluxer's newer voice server and calls directly between two devices
  aren't supported. Fluster tells you when a channel needs the official app.
- In encrypted calls, the screen is always shared with VP8 or VP9. H.264 and AV1 don't work reliably with the
  encryption of LiveKit's library.
- On X11, screen sharing always shows the first screen. On Wayland, your desktop asks which screen or window you want
  to share.
- Fluster asks which apps the others should hear: the ones you select, all except those, or all of them, each with its
  own volume. It shares no sound until you choose something, and the call itself is never part of it. This needs PipeWire
  or PulseAudio.
- H.264 is encoded by the graphics card if possible. On a Radeon RX 7900, that made the card's video unit hang in a test
  with nothing but noise at a very low bitrate, and Fluster crashed. If that happens to you, use another codec.

Files and notifications:

- Notifications only come while Fluster runs.
- On GNOME, the tray needs an extension like *AppIndicator*. Without a tray, closing the window ends Fluster.
- Fluster only runs on Linux.

It is young, so expect bugs, and keep the official app around for the rest.

## Your login

If the password store of your desktop is open when you sign in, like KWallet usually is, your login goes in there.
Otherwise it's in `~/.config/fluster/session.json`, which only your user can read. *Settings*, *Account* says where it is,
and moves it. The other settings are in `settings.json` next to that file.

## Start and tray

*Settings*, *Start and tray* lets you

- start Fluster when you log in to your computer, with or without its window,
- join a voice channel at the start, if you like with the microphone or all sound off (a right click on the channel does
  that, too),
- go back to the channel that you looked at last,
- turn off the icon in the tray, or let the window end Fluster when it's closed.

There's only one Fluster at a time. Starting it again shows the window of the one that runs.

## Files

Every channel has files with folders. You can upload several at once, drop them into the open folder, search, sort, rename,
move and delete them. If a name is taken, Fluster asks whether to skip the file, keep both, or overwrite the old one.

They are stored in the channel itself, so every Fluxer server works, and whoever can read the channel can read them:

- Each file is a message without a notification, that starts with its place, like 📁 `/pictures/cat.png`. People with
  other clients see it as a normal message with a file. Deleting that message deletes the file.
- *Files of this channel* is a pinned message with a list, so that Fluster doesn't have to read the whole channel to find
  them. It's made by people who may pin messages. Don't delete it.
- The limits for the size of a file are those of the server.

Playing videos and sound needs FFmpeg, and PDFs need Poppler's programs (`pdftocairo` and `pdfinfo`). The Nix package brings
them along.

*Settings*, *Transfers* has the folder for downloads, the limits for the speed, and how many run at the same time.

## Formatting

The `Aa` button next to the text shows what there is. The same buttons show up when you select something:

| | Keys |
|---|---|
| Code block | Ctrl+Shift+E |
| Code | Ctrl+E |
| Bold, italic, underlined | Ctrl+B, Ctrl+I, Ctrl+U |
| Crossed out | Ctrl+Shift+X |
| Spoiler, quote | |

With text selected, they go around it, and doing it again takes them away. Without, you can type right inside of them. In a
block of code, Enter starts a new line and Ctrl+Enter sends the message.

*More styles* has headings, lists, tasks, tables, links, footnotes, marked text, formulas and diagrams (Mermaid flowcharts).
*Settings*, *Text editing* shows how to write each one. While you write, you see above the text field how it will look. The
field itself always has the text as you typed it. Other clients show the styles that they don't know as they were typed.

## Sound

All of this is in the settings, below *Voice and video*, and works in the middle of a call:

- **Push to talk**, with a key or a mouse button. That one works while you're in Fluster's window. For other windows and
  games, choose a key in the settings of your desktop, see [below](#keys). The microphone can stay on for up to a second after
  you let go.
- **Voice activation**: what counts is whether it sounds like a voice, whether it's louder than the knob on the meter,
  or both. Together with push to talk, you have to hold the key *and* speak.
- **Noise removal** in four strengths, with the one from WebRTC or with a small neural network
  ([RNNoise](https://github.com/jneem/nnnoiseless)).
- **Echo removal**, **automatic volume**, and muting the keyboard while you type.
- Every microphone and every pair of speakers or headphones keeps its own settings, and gets them back when you choose it
  again.
- For what you hear: the same volume for everyone, others get quieter while you speak, and comfort noise.

Voice activation, the neural network and muting the keyboard delay your voice by 30 ms, because they have to hear a bit
of what comes next.

## Trying it without a second person

In the settings, below *Voice and video*:

- **Record** something and **listen** to it, the way others would hear it. The settings can be changed while it plays.
- **Play a sound** uses the speakers that you picked, at the volume that you picked.
- **Show the camera** shows its picture to you only.

*Notifications* has a button that shows one. All of these stay on your computer, and you can change devices in the
middle of a call.

## Setting up a music bot

*Settings → Bots* does everything that needs your account. Fluster doesn't run the bot itself, that's what the music
bot is for.

1. Give the bot a name and press *Create*. Fluster keeps its token until you close it, and never saves or shows it.
   For a bot that you have already, press *Make a new token*. The server asks for your password or a code then.
2. Choose a community and add the bot to it. You need the permission "Manage Community" there.
3. Choose the voice channel, who can play music, the volume and so on.
4. Press *Copy the settings file* and save it as `data-fluxer/ts3-musicbot.toml` on the computer that runs the bot.

The choices are saved with your other settings. The bot only reads its file when it starts, so copy it again and
restart the bot after a change.

## Running it

With Nix:

```sh
nix run github:Some1sm/fluster
```

This compiles it with the nixpkgs in `flake.lock` and takes a few minutes. The WebRTC library for calls comes from
nixpkgs, so it isn't compiled. To use your own nixpkgs, there's `callPackage ./nix/package.nix { }`.

People who run their own server can make it the default with
`fluster.packages.x86_64-linux.default.override { server = "https://chat.example"; }`.

If you build it for other people, [scripts/nix-cache.sh](scripts/nix-cache.sh) uploads the finished build to a branch
of a git server. With that address in `substituters` and your key in `trusted-public-keys`, Nix downloads it from there.

With Cargo (on NixOS, inside of `nix-shell`):

```sh
cargo run --release
```

Outside of Nix, the build downloads a WebRTC library from LiveKit, and needs the headers of the libraries in
[nix/libraries.nix](nix/libraries.nix) and libclang.

The login page has a field for the server. `fluster https://chat.example` and the `FLUSTER_SERVER` variable
fill it in.

`FLUSTER_CAMERA=test` sends a moving test picture, without touching a real camera.

## Keys

| Key | What it does |
|---|---|
| <kbd>Enter</kbd> | Send |
| <kbd>Shift</kbd>+<kbd>Enter</kbd> | New line |
| <kbd>↑</kbd> in an empty box | Edit your last message |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> | Copy the selected text, or the picture that is open |
| <kbd>Ctrl</kbd>+<kbd>V</kbd> | Paste text, files or a picture |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Go to a channel, a person or a file |
| <kbd>Ctrl</kbd>+<kbd>+</kbd>, <kbd>−</kbd> or <kbd>0</kbd> | Zoom in, out, or back to 100 % |
| <kbd>Esc</kbd> | Leave fullscreen, cancel a reply or an edit, or close the search or the settings |
| <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>↓</kbd> or <kbd>↑</kbd> | Go to the next or the previous unread channel |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>M</kbd> | In a call: turn the microphone on or off |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> | In a call: turn all sound on or off |

The last two work everywhere, for example while you're in a game. Your desktop watches them, if it has the
[portal](https://flatpak.github.io/xdg-desktop-portal/) for it. KDE Plasma and GNOME do. It asks once which keys to use,
also for the camera, for sharing the screen, for leaving the call, for push to talk, for turning the microphone off while
you hold a key, and for showing or hiding Fluster. Later, they are changed in the
settings of the desktop. *Settings*, *Keys* takes you there.

Without the portal, or with *Keys for other windows too* turned off, the keys only work in Fluster's window. You choose
them below *Settings*, *Keys* then, and mouse buttons work too.

## Searching

Type some words and press <kbd>Enter</kbd>. These narrow it down:

- `from:alice`, `from:"Alice B"` or `from:me`: who wrote it.
- `has:image`, `has:video`, `has:sound`, `has:file`, `has:link`, `has:embed`, `has:sticker` or `has:poll`: what
  is in it.

## Tests

`cargo test` runs the ones that need nothing else. The others sign in on a real server: `two_people_talk`
chats, `files_and_search` uploads files and finds them again, `bots` makes a few bots, and `two_people_call` makes
a call with a test picture. They create accounts and communities, so only point them at a server that you can
throw away. The last one also uses your default microphone and speakers.

```sh
FLUSTER_TEST_SERVER=http://localhost:8080 FLUSTER_CAMERA=test cargo test -- --include-ignored
```

## License

[AGPL-3.0-or-later](LICENSE.md), like the original.
