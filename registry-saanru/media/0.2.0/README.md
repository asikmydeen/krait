# media

What is playing, for the system to show, and the media keys of the user: play, pause, next, previous and a
place in the track. On macOS that is Now Playing in the menu bar, and on Linux what desktops and `playerctl` use
(MPRIS). It plays no sound itself: any player can use it.

```sh
saanru install media
```

```saanru
// A track that plays without sound, for the keys and the panel of the system.
mod std;
mod media;
use media::{Command, Track};
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {
    let session = media::open("com.example.player", "Player")?;
    session.take_all();
    session.now_playing(&Track::new("So What").with_artist("Miles Davis").with_length(562.0))?;
    session.playing(0.0, 1.0);
    while let Maybe::Yes(command) = session.next() {
        match command {
            Command::Play | Command::Toggle => println("play"),
            Command::Pause => println("pause"),
            Command::Next => println("next"),
            Command::Previous => println("previous"),
            Command::SeekTo(seconds) => session.playing(seconds, 1.0),
            Command::Stop => return Result::Ok(()),
        }
    }
    Result::Ok(())
}
```

In a window the commands come as messages:

```saanru
inbox.send_later_all(session.port(), |n: i64| -> Msg { Msg::Pressed(media::command(n)) });
```

[examples/player.snru](examples/player.snru) is a whole program with a window, three songs and all commands.

## What there is

| Function | Does |
|---|---|
| `media::open(id: str, name: str) -> Result<Session, String>` | tells the system about the program, until the `Session` is dropped. `id` is such as `com.example.player`, `name` is for people. There is one at a time |
| `media::nothing() -> Session` | a session that shows nothing and has no commands, for a program that goes on when `open` fails |
| `session.take(key: Key, on: bool)` | whether the program does this: `Key::Play`, `Pause`, `Toggle`, `Stop`, `Next`, `Previous` or `Seek`. At first it takes none |
| `session.take_all()` | it does all of them |
| `session.now_playing(&track) -> Result<(), String>` | shows another track, from its beginning. It plays if the last one did. An error is about the cover, and the rest is shown |
| `session.playing(position: f64, rate: f64)` | it plays from there, `rate` times as fast as normal. Say it at the start, after a seek, and for another rate. In between the system counts by itself |
| `session.paused(position: f64)` | it stands still there |
| `session.clear()` | nothing plays any more |
| `session.next() -> Maybe<Command>` | waits for the next command. Other tasks go on |
| `session.port() -> Port<i64>`, `media::command(n: i64) -> Command` | the same for a window |

All times are seconds. `Track::new(title)` has `with_artist`, `with_album`, `with_length` and `with_cover`. A
length of 0 is for what has no end, such as a radio. The cover is the bytes of a JPEG or PNG:
`with_cover(std::fs::read("cover.jpg")?)`.

A `Command` is `Play`, `Pause`, `Toggle`, `Stop`, `Next`, `Previous` or `SeekTo(seconds)`. It is only what the user
wants. The program does it, and then says so with `playing`, `paused` or `now_playing`.

## Good to know

- `Toggle` is what most keyboards and headphones send, so take it in any case.
- Take `Key::Next` away for the last track, and the system greys it out.
- With 64 commands waiting, more are dropped.

**macOS**

- The system shows a program from the first `playing` on, not while it was only paused.
- It gives the keys to one program, as a rule the one that played last.
- It takes the name and the icon from the app, which `saanru bundle` makes. Without that it shows the name of the file.
  `id` and `name` are not used.
- It hands over keys on the main thread. A window sees to that. Without one, `session.next()` does, so a program that
  only reads `session.port()` hears nothing.

**Linux**

- The name on the bus is `org.mpris.MediaPlayer2.` and `id`. If another program has it, `.instance` and the number of the
  process come after it.
- A desktop takes the icon from the file `id.desktop`.
- The cover is a file in `$XDG_RUNTIME_DIR` that only the user can read, and it goes with the track.
- `libdbus-1.so.3` is opened when the program runs. Without it, or without a session bus, `open` gives an error.
- For a program that takes only `Toggle`, `playerctl play` sends that while it is paused.

## Not covered

- Lists of tracks, volume, shuffle, repeat and ratings.
- Windows and web pages. The package does not build there.
- Sound: this package does not know what your program plays.

## Tests

In the folder of the package:

- `saanru test tests/media_test.snru` needs no desktop.
- `python3 tests/mpris.py` is for Linux. It starts a bus of its own, and calls, reads and listens as a desktop does,
  with `playerctl` too if it is there, and with the window of the example. It needs `dbus-daemon` and `python3-gi`.
- `saanru test tests/macos/center_test.snru` is for macOS. It reads back what the center has, and calls what the keys call. The
  system never hears that something plays, so your own music goes on.

The Krait 0.1.0 release was tested on macOS 27.3 and Ubuntu 24.04, with clang and gcc. Real keys were not pressed in these tests.

## Versions

0.2.0 is the first Saanru release. It comes from Krait package 0.1.0. [Krait version history](../../../registry/media/0.1.0/README.md#versions)
