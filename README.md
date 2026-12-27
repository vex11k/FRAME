# FRAME
Everything you need. Nothing you don't. A performance overlay for Windows 10/11.

## Use
Download frame.exe from Releases and run it. It asks for admin rights.
On Intel PCs it offers to install the PawnIO driver for CPU temperature and power.
Some anti-cheats may object to drivers. It pings 1.1.1.1 to measure latency.

## Tested
Intel i7-12700F with AMD RX 7800 XT. NVIDIA is untested.
AMD CPU temperature and power are not supported yet.

## Build
Put PresentMon-2.6.0-x64.exe (github.com/GameTechDev/PresentMon, MIT) and
IntelMSR.bin (github.com/namazso/PawnIO.Modules, LGPL-2.1) beside Cargo.toml,
then run: cargo build --release
