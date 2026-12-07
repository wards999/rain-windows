# Credits

**Rain for Windows** is a port of **[Rain](https://github.com/mariuszostrowski/rain)**, a macOS
screen saver by **Mariusz Ostrowski**, released under the MIT licence. All of the visual design, the
seven scenes, the rendering techniques, the drop simulation and the neon clock are his work. This
repository only translates them to Windows.

The port was made from the original at commit
[`6172313`](https://github.com/mariuszostrowski/rain/commit/6172313f568e447d91c30b21e7859e627a60b1bf)
(5 December 2026). Its licence notice is kept in [LICENSE](LICENSE), as the MIT licence requires.

This project is not affiliated with or endorsed by the original author. Please report problems with the
Windows version here, not on the original repository.

## Where each part comes from

| This repository | Original (`rain/`) |
|---|---|
| `shaders/rain.hlsl` | `Shaders.metal` (HLSL translation) |
| `src/renderer.rs` | `RainRenderer.swift` (Metal → Direct3D 11; MPS blurs replaced by own shaders) |
| `src/drops.rs` | `DropSimulation.swift` |
| `src/clock.rs` | `NeonClock.swift` (text drawn with GDI instead of Core Text) |
| `src/config.rs` | `RainOptions.swift` (options in the registry, Win32 settings window) |
| `src/scenes/mod.rs` | `SceneWorld.swift` |
| `src/scenes/street.rs` | `BokehField.swift` |
| `src/scenes/river.rs` | `RiverWorld.swift` |
| `src/scenes/tokyo.rs` | `TokyoWorld.swift` |
| `src/scenes/towers.rs` | `TowersWorld.swift` |
| `src/scenes/landing.rs` | `LandingWorld.swift` |
| `src/scenes/airport.rs` | `AirportWorld.swift` |
| `src/scenes/traffic.rs` | `TrafficWorld.swift` |
| `src/main.rs` | `RainView.swift` and `PowerState.swift` (screen saver host, frame pacing, battery) |

New in this port: the Windows screen saver host (`/s`, `/p`, `/c`), `build.rs` (shader compilation),
`src/shot.rs` (frame capture for testing) and the timer-based frame pacing.
