# Rain for Windows

Rain running down a misted window at night: a Windows screen saver.

> **This is a port of [Rain](https://github.com/mariuszostrowski/rain) by Mariusz Ostrowski**, a macOS
> screen saver (MIT licence). The design, scenes and rendering are his; this repository translates them from
> Swift/Metal to Rust/Direct3D 11. See [NOTICE.md](NOTICE.md) for what came from where. It is not affiliated
> with or endorsed by the original author.

It includes all seven scenes (Street, River, Tokyo, Skyscrapers, Landing, Airport,
Traffic jam) and the optional neon clock.

## Install

1. Download `rain.scr` from the Releases page, or build it (below).
2. Right-click `rain.scr` and choose **Install**. To keep it installed, first copy it to `C:\Windows\System32`.
3. In **Settings → Personalisation → Lock screen → Screen saver**, pick **rain**, then use **Settings…** to
   choose the scene and options.

## Options

| Option | Effect |
|---|---|
| Scene | One of the seven night scenes |
| Show the neon clock | The clock in the top-right corner (uses the Windows time format) |
| Heavy rain | More drops |
| Still camera | No slow drift |
| Different view on each display | Each monitor gets its own view of the scene |
| Save energy on battery | Lower resolution on battery (on by default) |
| Smooth motion | 60 fps at full resolution instead of 30 fps at 75%; about twice the power |

The options are stored in `HKCU\Software\RainSaver`.

## Power use

The design aim is the lowest load that still looks right. Measured on an RTX 4070 in a 1280×720 window:

| Setting | Frame rate | CPU (one core) | GPU |
|---|---|---|---|
| Default | 30 fps | 3–5% | under 0.5% |
| Smooth motion | 60 fps | about 10% | about 1% |

Frames are paced by a high-resolution timer, so the rate holds on any refresh rate (60, 144, 165 Hz…).
Nothing is drawn while the screen is covered or off.

## Build

You need Rust (MSVC toolchain) and Visual Studio 2022 Build Tools.

```
build.cmd          release build, writes rain.scr
build.cmd debug    debug build
```

To try it in a normal window, run `target\release\rain.exe /w` (Esc closes it). For testing in that
mode you can set `RAIN_SCENE` (street, river, tokyo, towers, landing, airport, traffic), `RAIN_CLOCK=1` and
`RAIN_SMOOTH=1`.

## Not ported

- The original's own-photo backgrounds.

## Licence

MIT, as the original: see [LICENSE](LICENSE), which keeps Mariusz Ostrowski's copyright notice.
Screenshots of the scenes are in the [original repository](https://github.com/mariuszostrowski/rain).
