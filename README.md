# VT-LINK

VT-LINK turns the Steel Battalion controller for the original Xbox (USB ID `0A7B:D000`) into a virtual Xbox 360 pad, keyboard and mouse. Buttons, sticks, pedals, gear lever, tuner dial and toggle switches can all be mapped. It runs on 64-bit Linux and 64-bit Windows 10/11.

The controller needs an original Xbox to USB adapter cable.

![The cockpit page, with a live drawing of the controller](https://raw.githubusercontent.com/Jacob7122/vt-link/main/docs/cockpit.png)

**Download:** [latest release](https://github.com/Jacob7122/vt-link/releases/latest) for Linux and Windows.

**State of testing:** the Linux version runs with a real controller, and its virtual pad reads correctly in SDL and in XInput under Wine. The presets have not been tried in games yet, and the Windows version has not run on a real Windows PC. [Reports are welcome](https://github.com/Jacob7122/vt-link/issues).

## Presets

Armored Core VI, Steel Battalion (for the Cxbx-Reloaded emulator), Mech Sim, Ace Flight, Flight Sim, Space Sim, FPS Gamepad, FPS Keyboard + Mouse, Racing and Blank. The controller's aiming stick stays where you leave it, so VT-LINK can track its movement like a mouse instead of turning the view forever.

![Mapping the aiming stick](https://raw.githubusercontent.com/Jacob7122/vt-link/main/docs/mapping.png)

## Linux

1. Run `packaging/linux/install-udev.sh` once. It gives your user access to the controller and to virtual input devices.
2. Plug the controller in again, then run `./vt-link`.

To add VT-LINK to your system instead of running it from this folder, use `packaging/linux/install.sh`.

`vt-link --headless` runs the last used profile without a window, with the output already armed. Stop it with Ctrl+C.

## Windows

Two drivers are needed once: WinUSB for the controller, installed with Zadig, and [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases) for the virtual pad. `SETUP.txt` (in the source: `packaging/windows/SETUP.txt`) has the steps and how to undo them. Then run `vt-link.exe`.

In Zadig, check that the USB ID reads `0A7B D000` before you install anything. Otherwise you may replace the driver of another device.

ViGEmBus is retired and gets no more updates. Its last release, 1.22.0, is made for Windows 10 and 11.

## Use

- **Profiles** hold the bindings, axis tuning and lamp settings for a game.
- **Presets** are built-in profiles to start from.
- **Steel Battalion itself:** a real Xbox does not need VT-LINK. On a PC, Cxbx-Reloaded can read the controller directly (close VT-LINK first) or through the "Steel Battalion" preset, whose description has the setup steps. The game may not be playable there yet: check the emulator's compatibility list. xemu does not support this controller.
- **Arming:** nothing reaches your games until you arm the output. Disarming releases every key and button.
- **Files:** your profiles and settings are in `~/.config/vt-link` on Linux and `%APPDATA%\vt-link` on Windows.

## Known limits

- The Windows exe is not signed, so SmartScreen may warn about an unknown publisher.
- Start VT-LINK before your game. On Linux the system also exposes the controller as a "Generic X-Box pad" while VT-LINK is not running, and a game that is already open may keep listening to that one.
- Some anti-cheat systems may reject virtual input. Check a game's rules before you use VT-LINK online.
- Keys are sent by their position on a US keyboard. On other layouts, a key named here may type a different character.
- On Windows, a game that runs as administrator ignores keyboard and mouse input from VT-LINK unless VT-LINK also runs as administrator.
- On Windows without ViGEmBus, only keyboard and mouse bindings work. VT-LINK shows a warning and connects the pad by itself once the driver is installed.

## Build

You need Rust with the targets `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu`, `cargo-zigbuild` with Zig, and Python 3. LLVM's `llvm-windres` is optional and adds the icon and version info to the exe.

    packaging/build-release.sh

The archives are written to `dist/`.

## Legal

VT-LINK is under the [MIT License](LICENSE). The fonts in `crates/gui/assets` are under the SIL Open Font License. The downloads include `THIRD-PARTY.txt` with the licences of all built-in components.

This is an unofficial fan tool. It is not affiliated with or endorsed by Capcom or Microsoft. Steel Battalion and Xbox are trademarks of their respective owners.
