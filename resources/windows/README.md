# Windows resources

The Sniptale Iris B2 package supplies the application icons and the tray animation. Resource 101 supplies the main icon for the application, the installer, and the tray. Resources 102 and 103 supply static alternatives for recording and pause.

Each ICO file contains 18 sizes from 16 to 256 pixels. The [resource check](../../tooling/release/windows/verify_windows_resources.py) lists the required sizes. The PNG files in `icons` contain the main design at each size.

Each strip in `tray/strips` contains 17 frames. Each matching sheet in `tray/timer` contains the timer plates and digits. The [tray renderer](../../src/tray/icon/pixels.rs) uses these sheets without a font installation. The digits use the existing [Golos UI license](../../ui/src/styles/fonts/golos-ui/LICENSE.txt).

The [transition table](../../src/tray/icon/motion.rs) uses the start, pause, resume, stop, and paused stop sequences from the package. The files in `tray/timer/examples` show the expected result at 1 minute and 23 seconds.
