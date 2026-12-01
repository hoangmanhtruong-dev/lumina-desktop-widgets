Lumina Desktop Widgets 1.0.4 redesigns Settings, rebuilds the Music widget on an event-driven engine and polishes Desktop Mode.

## What's new

- **Liquid Frosted Glass Settings**: redesigned Settings with colorful squircle sidebar icons, inset grouped glass cards and smoother toggles, sliders and template cards.
- **Hover-to-expand Dynamic Island**: the island expands smoothly on hover and collapses when the cursor leaves.
- **Rebuilt Music widget**: a zero-idle-CPU, event-driven SMTC engine with 7 layouts, album-art Ambient Glow, a per-app volume mixer, multi-session switching, Shuffle/Repeat and a quick YouTube Music launcher/search. Legacy Cover Flow, responsive and theme modules were consolidated into the new view.
- **Pomodoro Studio**: four new Pro styles and an updated timer model.
- **Desktop Mode polish**: refined glass Notification Center, a bottom-edge dwell on the Dock so controls of maximized apps are never blocked, and stutter-free app exit and taskbar toggling.
- **Launcher & layouts**: improved App Dock host/popup handling and layout templates.

## Lumina Pro

Pro is available as monthly, yearly or lifetime add-ons in the Microsoft Store (`lumina_pro_monthly`, `lumina_pro_yearly`, `lumina_pro`).

## Install (portable)

Download `Lumen-1.0.4-windows-x86_64.zip`, extract the complete ZIP to a writable user folder and run `Lumen.exe`. Python, Node, Rust and Visual Studio do not need to be installed. Verify the download against the attached `.sha256` file.

Optional Python entry points (Python 3.10+, no pip packages) launch the same `Lumen.exe`:

- `python runtime/launch_lumen.py`
- Double-click `runtime/Launch Lumen.pyw`

**Updates:** General Settings → Updates checks this repository's stable releases, verifies the portable archive and applies it at restart. Config, notes, browser profile and layout are preserved.

Target: Windows 10/11 x64; no native ARM64 or 32-bit build. The portable build is unsigned, so SmartScreen may warn on first launch. The Microsoft Store edition is updated by the Store.
