# Why Is My PC Slow?

**A tiny Windows tray app that tells you in plain words why your PC or laptop is slow, and which app is causing it.**

[![Latest release](https://img.shields.io/github/v/release/Lahik/why-is-my-pc-slow)](https://github.com/Lahik/why-is-my-pc-slow/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform: Windows](https://img.shields.io/badge/platform-Windows-0078D6)

**[Download the app](https://github.com/Lahik/why-is-my-pc-slow/releases/latest/download/why-is-my-pc-slow.exe)** (one file, under 1 MB, nothing to install)

![Why Is My PC Slow showing that memory is almost full, a list of apps by memory use, and the last hour of CPU, memory and disk use on Windows](docs/why-is-my-pc-slow-windows-tray-app.png)

## Why

Task Manager shows a wall of numbers and leaves the thinking to you. When a laptop starts lagging, you want one answer: what is slowing it down, and what can I do about it? This app gives you that answer in one click, and stays so light that it never becomes part of the problem.

## Features

- **Says why your PC is slow**: memory almost full, processor at its limit, disk too busy, an app that froze, a full system drive, battery saver, or no restart for weeks
- **Suggests what to do** for each reason
- **Live CPU, memory and disk use** with small charts
- **Apps sorted by CPU, memory or read/write speed**. All processes of one app are added up, so a browser is one line and not 30
- **Finds hidden memory use** that belongs to no app in the list, and names a possible suspect when there is one
- **Mini bar**: a small always-on-top bar with CPU, memory and disk percentages, horizontal or vertical
- **History**: charts of the last hour and a list of slow moments with their cause, so you can check *after* the lag
- **Closes an app safely**: it always asks you first, then asks the app to close normally so you can save your work. Force close is a separate second question
- **Dark and light theme**, follows your Windows setting
- **Portable**: one `.exe`, no installer, no admin rights, no .NET or other downloads
- **Private**: it never uses the network

### What it never does

It does not close anything by itself, does not "clean" memory and does not delete files. "RAM cleaners" often make a PC slower, because Windows has to load everything again.

## Mini bar: CPU, RAM and disk usage always on screen

![Small always-on-top bar showing CPU, RAM and disk usage percentages on Windows, horizontal and vertical, next to its settings](docs/cpu-ram-disk-usage-mini-bar-windows.png)

Turn on **Mini bar on screen** at the bottom of the panel. Drag it where you like, and click it to open the full panel. A value turns orange when it gets busy and red when it slows you down.

Click **Settings** to choose the direction, which values to show, and whether to add small details such as free memory. It hides by itself while a video, game or presentation is in full screen.

## How light is it?

Measured on the laptop it was built on (Intel Core i5-1135G7, Windows 10, about 500 running processes):

| | Memory (private) | Processor |
| --- | --- | --- |
| In the tray | about 2 to 4 MB | about 0.01% |
| With the mini bar | about 2 to 4 MB | about 0.01% |
| Panel open | about 5 MB | about 0.6% |

## Install

1. [Download `why-is-my-pc-slow.exe`](https://github.com/Lahik/why-is-my-pc-slow/releases/latest/download/why-is-my-pc-slow.exe) and put it in a folder where it can stay.
2. Double-click it. The panel opens, and three small bars appear next to the clock.
3. Optional: click **Settings** in the panel and turn on **Start with Windows**.

**Windows shows "Windows protected your PC"?** That appears for new apps without a paid certificate. Click **More info**, then **Run anyway**. If you would rather not, you can [build it yourself](#build-from-source).

**Cannot see the icon?** Click the **^** arrow next to the clock and drag the three bars onto the taskbar.

**Requirements:** 64-bit Windows 10. Windows 11 should work too, but has not been tested yet.

**Remove it:** turn off **Start with Windows**, right-click the tray icon, choose **Exit** and delete the file. A few small settings stay in the registry under `HKEY_CURRENT_USER\Software\WhyIsMyPcSlow`, which you can delete too.

## How to use

| Do this | What happens |
| --- | --- |
| Click the tray icon | Open or close the panel |
| Point at the tray icon | See CPU, memory and disk use |
| Click **CPU**, **Memory** or **Read/write** | Sort the apps |
| Click the **X** next to an app | Close it, after a confirmation |
| Click **Mini bar on screen** | Show or hide the mini bar |
| Click **Settings** | Change the mini bar and startup |
| Click the pin | Keep the panel open while you work |
| Drag the top of the panel | Move it |
| `Esc`, arrow keys, `Tab` | Close, scroll, switch tabs |
| Right-click the tray icon | Menu with the mini bar, settings, startup and **Exit** |

The three bars in the tray icon are processor, memory and disk. Green is fine, orange is busy, red is what slows you down.

A lock means the app belongs to Windows or runs as a service, so closing it is blocked.

## FAQ

**Why is my laptop so slow all of a sudden?**
Most often memory is full, one app is using the whole processor, or the disk is busy with an update or a virus scan. Open the panel while it is slow and read the first line. If it is over already, look under **History**.

**How do I find out which app is slowing down my computer?**
Open the **Apps** tab and click **CPU**, **Memory** or **Read/write**. The app at the top uses the most.

**Why is my memory almost full when no app uses that much?**
Drivers and services can hold memory that belongs to no app. The panel points it out when it is a lot. Restarting the PC usually frees it.

**Is it safe to close the apps it shows?**
Windows' own parts are locked. Other apps are asked to close normally first, so they can offer to save your work. Only ending an app at once can lose unsaved work. That is a separate red button, and it ends only the processes you confirmed.

**How can I always see CPU and RAM usage on my screen in Windows?**
Turn on the mini bar. It stays on top of other windows, and you can drag it to any corner.

**Does "Read/write" mean disk use?**
Mostly. It is everything an app reads and writes, which can include files that are already in memory. The disk figure at the top is the real use of the disk.

**Why are the numbers a little different from Task Manager?**
Task Manager measures at other moments, counts processor speed differently and groups some apps in another way.

**Does it make my PC faster by itself?**
No. It shows you the cause, and you decide what to do.

**Does it work with a screen reader?**
Not yet. The panel can be used with the keyboard for scrolling and switching tabs only.

## Works well next to

[Claude Session Overlay](https://github.com/Lahik/claude-code-session-overlay), which shows all your running Claude Code sessions on Windows. The panel opens beside that overlay and moves aside when the overlay grows.

## Build from source

Install [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain. Visual Studio is not needed.

```bat
rustup toolchain install stable-x86_64-pc-windows-gnu
git clone https://github.com/Lahik/why-is-my-pc-slow.git
cd why-is-my-pc-slow
cargo +stable-x86_64-pc-windows-gnu build --release
```

The app is written to `target\release\why-is-my-pc-slow.exe`. Run the tests with `cargo test`.

## How it works

It is written in Rust and talks to Windows directly, without a browser engine or a UI framework, which is why it needs so little memory. In the tray it reads the totals every 5 seconds (every 2 with the mini bar) and the list of processes once a minute. The list is read more often only while the panel is open. History is kept in memory and is gone when you exit.

The advice lives in [`src/analyse.rs`](src/analyse.rs) as short, readable rules.

## Contributing

Issues and pull requests are welcome, especially new reasons for a slow PC. If it helped you find what was slowing yours down, a ⭐ helps other people find it.

## License

[MIT](LICENSE)

This is an independent project. It is not made by, affiliated with or endorsed by Microsoft or Anthropic. Windows is a trademark of Microsoft. Claude is a trademark of Anthropic.
