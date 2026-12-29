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
runs on. This fork adds what was missing to use it as a chat client.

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
- Pictures, embeds, links, mentions, code blocks and spoilers.
- Joining a community with an invite link.
- Reconnecting by itself.

## What doesn't work yet

- Voice, video and screen sharing.
- Sending files, desktop notifications, search, threads and forums.
- Bold, italics and other inline formatting is shown as it was typed. Custom emoji are shown by their name.
- Muted channels still show up as unread.
- Making an account and changing settings happen on the website.

It is young, so expect bugs, and keep the official app around for the rest.

The session token is saved in `~/.config/fluster/session.json`, which only your user can read.

## Running it

With Nix:

```sh
nix-build -E 'with import <nixpkgs> { }; callPackage ./nix/package.nix { }'
./result/bin/fluster
```

People who run their own server can make it the default with
`callPackage ./nix/package.nix { server = "https://chat.example"; }`.

With Cargo (on NixOS, inside of `nix-shell`):

```sh
cargo run --release
```

The login page has a field for the server. `fluster https://chat.example` and the `FLUSTER_SERVER` variable
fill it in.

Keys: <kbd>Enter</kbd> sends, <kbd>Shift</kbd>+<kbd>Enter</kbd> makes a new line, <kbd>↑</kbd> in an empty
box edits your last message, <kbd>Esc</kbd> cancels a reply or an edit.

## Tests

`cargo test` runs the ones that need nothing else. `two_people_talk` signs in and chats on a real server. It
creates accounts and communities, so only point it at one that you can throw away:

```sh
FLUSTER_TEST_SERVER=http://localhost:8080 cargo test -- --include-ignored
```

## License

[AGPL-3.0-or-later](LICENSE.md), like the original.
