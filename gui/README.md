# Fingerprint Remover, desktop app

A native app, written in Rust with [egui](https://github.com/emilk/egui), for the
Python engine in the folder above.

- Add files or whole folders, by button, drag and drop, or on the command line.
- Drag the divider on the spectrogram to compare the original (warm) with the
  cleaned file (cool), or switch to **Difference** to see what got quieter or louder.
- Switch playback between the two without losing your place.
- Originals are never changed. Results go next to them as `name_clean.ext`, or into
  a folder you choose, and an existing file is never replaced.

## Run

You need [Rust](https://rustup.rs) and Python 3.10 or newer.

```
cd gui
cargo run --release
```

The first time, press **Set up**. That downloads the engine's Python packages
(about 500 MB on disk) into the app's own data folder.

The built program is `target/release/fingerprint-remover-gui`. It looks for the engine
in the folders above it, so keep it inside this repository or set
`FINGERPRINT_ENGINE_DIR`.

On Linux, building also needs the ALSA headers (`libasound2-dev` on Debian and Ubuntu).

## Keys

| Key | Does |
| --- | --- |
| Space | Play or pause |
| X | Switch between original and cleaned |
| Left, Right | Skip 5 seconds |
| Up, Down | Previous or next file |
| Delete | Remove the file from the list |

## Settings from the environment

| Variable | Sets |
| --- | --- |
| `FINGERPRINT_ENGINE_DIR` | The folder with `ai_audio_fingerprint_remover.py` |
| `FINGERPRINT_PYTHON` | A Python that already has the packages |
| `FINGERPRINT_DATA_DIR` | Where **Set up** installs the packages |

## Tests

```
cargo test                          # no Python needed
cargo test --lib -- --ignored       # needs an audio device
FINGERPRINT_PYTHON=/path/to/python cargo test --test app -- --ignored cleans
FINGERPRINT_DATA_DIR=/empty/folder cargo test --test app -- --ignored sets_up
```

Set `FINGERPRINT_SHOTS` to a folder to save screenshots of each screen.

## How it fits together

`gui_bridge.py`, next to the engine, takes one JSON request on stdin and answers with
one JSON event per line. The app starts it for each run and stops it to cancel.

The interface font is [Geist](https://github.com/vercel/geist-font), under the
[SIL Open Font License](assets/Geist-OFL.txt).
