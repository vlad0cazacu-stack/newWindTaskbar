# mWT: modern windows taskbar

The Windows 11 taskbar, rebuilt around you: taskbar, Start and search, Alt+Tab, quick settings and clipboard history in one app. Close it and the Windows taskbar comes right back.

> **mWT is a modified version of [Solis](https://github.com/canraenn9/solis) 1.3.0 by canraenn9**, under the same GNU GPL v3.0 license. It is not affiliated with or endorsed by the original project.
>
> Changes (December 2026):
> - The in-app updater is removed. mWT never looks for, downloads or installs new versions.
> - The app is renamed from Solis to mWT, including its settings folder, startup entries and stored credentials, so it does not share data with Solis.
>
> The icon and the pictures below are still those of Solis. `docs/` and `marka/` are the original project's material and describe the original app.

## Why mWT

### 🪟 Alt+Tab, live

The window you pick glides to the middle and grows, its neighbors step back. These are live pictures of your windows, so a playing video keeps playing.

<img src="docs/img/alttab-en.webp" alt="Alt+Tab, live" width="100%">

- Start typing to search your windows. If none matches, mWT suggests an installed app.
- Press a number to jump straight to that window.
- Close windows without leaving the screen.
- A quick tap still takes you to the previous window at once.

### 🏝️ Dynamic island

Your music plays on a little spinning record and the island takes on a dark shade of the album's color. Volume, new notifications, timers, the stopwatch and alarms show up in the same place, and you can stop an alarm right there.

<img src="docs/img/ada-en.webp" alt="Dynamic island" width="100%">

- Turn the wheel over the island to change the volume of your PC.
- Click it to open a panel with your day: music, weather, calendar and to-dos. Use the pencil to choose the cards.
- A screenshot you take appears there, ready to be dragged anywhere.

### 🌞 The sunny friend

A small sun can live on your bar. It is off until you add it from **Edit the bar**.

<img src="docs/img/gunes-en.webp" alt="The sunny friend" width="100%">

- It winks, hops and looks around, and follows your mouse with its eyes.
- When music plays it puts on sunglasses and dances.
- Click it and it jumps for joy.
- At night it falls asleep.

### 🔎 Start and search

Pinned apps, the ones you use most and the full list, the way you know it from Windows. Start typing and it finds apps, files, Windows settings, sums and currencies. Right-click an app to pin it, run it as administrator, open its folder or uninstall it.

It opens with the Win key. If you like the Windows one better, a single switch gives the key back.

<img src="docs/img/baslat-en.webp" alt="Start and search" width="100%">

### 📋 Clipboard history

Text, images and files with Win+V, next to emoji and symbols. Kept in memory only; pinned items are stored encrypted.

There is a search for emoji and GIFs, a page of kaomoji and symbols, and your favorites stay at hand. Text that looks like a password is never saved to disk.

<img src="docs/img/pano-en.webp" alt="Clipboard history" width="100%">

### 🧩 A bar you arrange

Over 100 widgets: clock, weather, calendar, tasks, system, markets, news, notes and more. Drag them onto the bar, drag them off to remove.

<img src="docs/img/widget-en.webp" alt="A bar you arrange" width="100%">

Hold a widget and drag it, no edit screen needed. Give each one its own color, or group several in a folder.

### 🗂️ Little apps above the bar

Agenda, notes, calculator, mail, notifications and window layouts open in a card right above the bar. No new window, no account.

Notes have colors and save themselves. The agenda understands "tomorrow 15:00 dentist". Mail lets you read, reply and write, and connects straight to your own provider.

<img src="docs/img/kartlar-en.webp" alt="Little apps above the bar" width="100%">

### 🎛️ Quick panel

Sound, network, Bluetooth, brightness, power mode and app volumes.

The energy saver is one click away, and a second page holds the shortcut keys you pick. Turn the wheel over the panel button to change the volume.

**🍃 Calm mode.** One switch keeps every decoration still. mWT does the same on its own while energy saver is on.

<img src="docs/img/hizli-en.webp" alt="Quick panel" width="100%">

### 📊 AI limits

See how much of your Claude Code, Codex and Antigravity limits is used and when they reset, right on the bar.

The numbers come from the programs already on your PC. mWT asks for no key and never reads your sign-in.

<img src="docs/img/limit-en.webp" alt="AI limits" width="100%">

### 🎨 Your look

32 themes, seven of them in two colors, and ready-made bar styles: Droplet, Mist, Quartz, Fog, Lake, Air and Classic. Every widget can have its own color. Bottom, top, left or right, on every screen.

Together with mWT's own look that makes eight, and you change between them with one click.

<img src="docs/img/stiller-en.webp" alt="Your look" width="100%">

<img src="docs/img/temalar-en.webp" alt="Your look" width="100%">

### 🗔 Window layouts and profiles

Save the apps you use for study, games or work together with their places on the screen. One click opens them all and puts each one where it belongs. Profiles do the same for the bar: a different set of widgets for each part of your day.

<img src="docs/img/duzen-en.webp" alt="Window layouts and profiles" width="100%">

### 🎄 New Year lights

A string of small lights glows along the bar, one after another. It is off by default; the switch is **New Year effect** in **Behavior**.

<img src="docs/img/isik-en.webp" alt="New Year lights" width="100%">

### And more

<table>
<tr>
<td width="50%" valign="top"><b>📌 Your apps, your order</b><br>Drag apps into folders and back out, or put them right next to Start and Files. Turn the wheel over an app to change only its volume.</td>
<td width="50%" valign="top"><b>🖥️ Made for several screens</b><br>A bar on every screen. If you like, each one hides only when a window fills its own screen, and returns when the mouse touches the edge.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🧰 Handy tools</b><br>Copy text from any spot on the screen, pick a color, keep files on a shelf, and see the battery of your headphones and how long you used each app. All of it stays on your PC.</td>
<td width="50%" valign="top"><b>🌍 11 languages</b><br>The app follows your Windows language, or pick one yourself.</td>
</tr>
</table>

## Install

1. Build **mwt.exe** yourself (see below).
2. Open the file. It is not code-signed, so Windows may show a blue SmartScreen warning: choose **More info > Run anyway**.
3. On the welcome screen choose what mWT should take over, then press **Start**. Not sure yet? **Try it first** opens mWT next to the Windows taskbar and takes over no keys.
4. Right-click the bar and choose **Edit the bar** to make it yours.

Made for Windows 11 (64-bit).

### What it changes on your PC

- `%USERPROFILE%\.mwt`: your settings, to-dos, notes, window layouts and pinned clipboard items (encrypted). If mWT starts with the computer, a copy of the program also goes into its `bin` folder, so you can delete the downloaded file.
- Windows Credential Manager, only if you use mail: your mail app password, under a name starting with `mWT/`. Signing out on the mail card deletes it.
- `%TEMP%\mWT`: temporary copies of the screenshots you take with mWT.
- If **Start with the computer** is on: one scheduled task and one startup entry in the registry, both named mWT.
- While mWT runs, the Windows taskbar is hidden. It comes back when mWT closes, even after a crash.

It needs no administrator rights and installs no driver or service. Windows settings such as sound, Wi-Fi or dark mode change only when you change them in mWT.

## Uninstall

1. If you use mail, sign out on the mail card. Then right-click the bar, choose **Edit the bar**, open **Behavior** and turn off **Start with the computer**. This removes the task and the startup entry.
2. Right-click the bar and choose **Quit mWT**. The Windows taskbar comes back.
3. Delete the `%USERPROFILE%\.mwt` folder (paste the path into File Explorer). Your mWT settings go with it.
4. Delete the downloaded **mwt.exe** and, if it exists, the `%TEMP%\mWT` folder.

Do step 1 before deleting the folder, otherwise the startup entries stay behind.

## Privacy

mWT has no server, no account and no telemetry. It collects nothing. Widgets talk directly to their own source, and only while you use them:

| Widget | Goes to | What is sent |
| --- | --- | --- |
| Weather | open-meteo.com | the city you type and its coordinates |
| News | rss.dw.com, trthaber.com | nothing about you |
| Prices | Yahoo Finance | the symbol you look at |
| Game deals | epicgames.com, steampowered.com | your country and language |
| Latency | 1.1.1.1 | a ping |
| Mail | your own mail provider | your address and app password, over an encrypted connection |
| GIFs in Win+V | api.klipy.com, only when you open the GIF tab | the words you search and your language |
| AI limits | the Claude Code, Codex or Antigravity program on your PC, which asks its own service | nothing by mWT; it never reads your sign-in |

## Build it yourself

You need [Rust](https://rustup.rs) and [w64devkit](https://github.com/skeeto/w64devkit/releases) (put its `bin` folder on your PATH). `rust-toolchain.toml` picks the right version.

```powershell
# once, after installing w64devkit
Get-ChildItem "$(Split-Path (Split-Path (Get-Command gcc).Source))\lib\gcc\*\*\libgcc.a" | Copy-Item -Destination { "$($_.DirectoryName)\libgcc_eh.a" }

git clone https://github.com/vlad0cazacu-stack/newWindTaskbar.git
cd newWindTaskbar
cargo test
cargo build --release --locked
```

The result is `target\release\mwt.exe`. Settings live in `%USERPROFILE%\.mwt` as plain text files.

## License

mWT is a modified version of [Solis](https://github.com/canraenn9/solis) by canraenn9, changed in December 2026. Like the original, it is free software under the [GNU GPL v3.0](LICENSE). You may use, study, change and share it; versions you distribute must stay open under the same license. Notices for the libraries it uses are in [THIRD-PARTY.txt](THIRD-PARTY.txt).

The interface is made with [Slint](https://slint.dev).
