# audio

Plays sound files, and reads their tags: a queue without gaps, seeking, volume, speed, events for a window, and the samples
for a visualizer. It uses what macOS and Linux have, so a program needs nothing else to be built.

```sh
krait install audio dsp
```

```krait
// Plays the files on its command line, and shows what is heard.
mod std;
mod audio;
mod dsp;
use audio::Event;
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {
    let player = audio::Player::new()?;
    for i in 1..arg_count() { player.add(arg(i)); }
    player.play();

    let spectrum = dsp::Spectrum::new(2048);
    let events = player.events();
    while player.is_playing() || events.len() > 0 {
        while let Maybe::Yes(e) = events.try_receive() {
            match e {
                Event::Started(n) => println(arg(n), player.length() / 1000, "seconds"),
                Event::Ended(_) => {}
                Event::Failed(n, why) => println(arg(n), why),
                Event::Device(name) => println("now on", name),
            }
        }
        let loud = spectrum.of(&player.heard(2048));
        for x in dsp::bands(&loud, player.sample_rate(), 16, 40.0, 16000.0) { print(if dsp::decibels(x, -60.0) > -30.0 { "#" } else { "." }); }
        print("\r");
        sleep_ms(33);
    }
    Result::Ok(())
}
```

`examples/play.kr` is this with nicer bars, and `examples/window.kr` a player with a window, the cover and buttons.

## In a window

`player.events()` is a [`Port`](https://github.com/asikmydeen/krait/blob/main/docs/STDLIB.md#ports), so each event becomes a message:

```krait
// fragment
enum Msg { Audio(audio::Event), Toggle, Frame, Read(Result<audio::Tags, String>) }

let player = audio::Player::new()?;
inbox.send_later_all(player.events(), |e: audio::Event| -> Msg { Msg::Audio(e) });
```

- Keep the player in the model. `update` calls it, and puts the place, the length and the bars into the model for `view`.
- `if m.is_playing { column(on_frame = |ms: i64| -> Msg { Msg::Frame }) {} }` brings a message for each frame of the screen while it plays,
  and none while it does not.
- Nothing of the player waits for a file. `audio::tags` does, so give it to a thread:
  `inbox.send_later({ let task = on_thread(|| -> Result<audio::Tags, String> { audio::tags(path) }); async { Msg::Read(task.await) } })`.
- `std::ui::picture(tags.cover)` is the picture for `image`.

## On Linux

The program needs GStreamer when it runs, not when it is built. Most desktops have it. If it is missing, `Event::Failed` and `tags` say so:
`apt install gstreamer1.0-plugins-good` adds it, with MP3, FLAC, Ogg, Opus and WAV. AAC needs `gstreamer1.0-libav`. Sound goes to PipeWire or PulseAudio.
When the user chooses another device there, they move it, and `Event::Device` tells its name.

## The player

| Function | What it does |
|---|---|
| `audio::Player::new() -> Result<Player, String>` | one that the user hears, on the device that he has chosen. It opens the device when it plays, and gives it back half a second after a pause or the end |
| `audio::Player::to_file(path: str, rate: i64)` | one that nobody hears. It is as fast as the first, and writes a WAV file, which is complete when the player goes |
| `audio::Player::to_memory(rate: i64)` | one that only goes on in `render` |
| `p.open(path: str) -> i64` | a file in place of all others, from its start. Gives the number of the track. If the player plays, it is heard at once |
| `p.add(path: str) -> i64` | a file behind the others |
| `p.play()`, `p.pause()`, `p.is_playing() -> bool` | after the last track has ended, `play` begins with those that were added since, or with the last one again |
| `p.skip() -> bool` | the next track; false if there is none |
| `p.clear()` | the tracks behind the one that is heard go |
| `p.seek(ms: i64)`, `p.position() -> i64`, `p.length() -> i64` | in milliseconds. After `seek`, `position` is the new place at once. The length is 0 until the file is open, which it is when the track has started |
| `p.track() -> i64` | the number of the track that is heard, or 0 |
| `p.set_volume(volume: f64)` | from 0.0 to 1.0, for this player only |
| `p.set_rate(rate: f64)` | the speed, from 0.25 to 4.0. Tones stay as high as they are |
| `p.events() -> Port<Event>` | what happens |
| `p.heard(n: i64) -> Vec<f64>` | the last `n` samples that were heard, both ears in one, up to 16,384. Silence while it does not play. The volume does not change them |
| `p.heard_both(n: i64) -> Vec<f64>` | the same with the ears apart, left and right in turns. What is opposite in both ears is silence in `heard`, and not here |
| `p.sample_rate() -> i64` | how many of these there are in a second |
| `p.outputs() -> Vec<Output>` | the devices that sound can come out of now: the chosen one first, then the one of the system, then the others. An `Output` has an `id` that stays the same from one start of the computer to the next, a `name`, a `kind` (`BUILTIN`, `USB`, `BLUETOOTH`, `AIRPLAY`, `DISPLAY`, `VIRTUAL`, `OTHER`), `is_default` and `chosen`. Nothing is opened |
| `p.set_output(id: str) -> Result<(), String>` | the sound goes to the device with this `id`, and stays there when the device of the system changes. "" is that one. What plays is made again for it, and goes on where it was, after a moment. Only for a player `new()`: another one has no device. On Linux the system moves the sound itself, and nothing is listed |
| `p.render(frames: i64) -> Vec<f32>` | for `to_memory`: the next frames, left and right in turns |

| Event | When |
|---|---|
| `Event::Started(n)` | track `n` is heard. Not again after a pause or a seek |
| `Event::Ended(n)` | track `n` was heard to its end. Not when the user left it before |
| `Event::Failed(n, why)` | track `n` cannot be played, because of its file or because there is no device. After a bad file comes the next track. This can come while the track before is still heard, since files are opened ahead |
| `Event::Device(name)` | the sound comes out of another device now |

- **No gap**: the first sample of a file follows the last one of the file before, also with other rates. For MP3 and AAC what the encoder put
  around the sound is left out.
- A player keeps the rate that the device had when it was made. Files with another one are converted, and those with more than two channels mixed.
- A jump fades from the old place to the new one in 256 frames, and `pause` fades out in 10 ms, so nothing clicks.
- The player stops when it is dropped. It cannot be given to another thread.
- `krait run --interp` and pages have no sound.

## Tags

`audio::tags(path: str) -> Result<Tags, String>` gives `title`, `artist`, `album`, `album_artist`, `track`, `disc`, `length` in milliseconds and `cover`,
the bytes of a picture. A text is empty and a number 0 when the file does not say it. It reads ID3 of all versions, MP4, FLAC, Ogg, WAV, AIFF and CAF.
This part is written in Krait, so a damaged file cannot do more than give wrong tags.

## Tests without noise

With `KRAIT_AUDIO=-` in the environment `Player::new()` plays to nobody, as fast as to a speaker, and with `KRAIT_AUDIO=out.wav` into that file.
So the tests of a program make no noise, and also run where there is no device.

## How it works

A thread of the player reads files and puts samples for half a second into a ring. The thread of the system that plays takes them from there: it takes no lock and
allocates nothing. On macOS files are read with `AVAudioFile`, and `AVAudioEngine` plays. On Linux GStreamer does both. All between them is the same C.

## Tests

`krait test tests/audio_test.kr`, in the folder of the package. All of it goes into memory and into files. `tests/device.kr` is the only program that opens the
device: it plays three seconds of silence, says what the player tells, and leaves the device and its volume as they are.

## Versions

- 0.1.4: the same as 0.1.3, without a test script that was not meant to be in it.
- 0.1.3: `outputs` leaves out the aggregate that the system makes of the device of the system for its own routing, which came
  and went under a name of its own. An AirPlay receiver is listed while the system routes to it; macOS gives a program no
  other way to reach one, so Control Center stays the way to a HomePod or an Apple TV.
- 0.1.2: `outputs` and `set_output` let a program choose the device that its sound comes out of, as the AirPods of the user, and
  stay there when the system's device changes. A device that is gone gives an `Event::Device` and the sound returns to the one of the system.
- 0.1.1: `Tags` has `disc`, the number of the disc. `heard_both` gives both ears. A damaged file is an `Event::Failed` or ends early, where some ended the program;
  samples that are no numbers are silence. `position` stays at the new place after a seek. The end of an Opus file after a seek is `Event::Ended`.
- 0.1.0: the first one.
