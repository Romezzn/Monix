# PawnIO modules

Unmodified binaries from [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) release 0.2.12
(`release_0_2_12.zip`, SHA-256 `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`).
Licensed under LGPL-2.1 (see `COPYING`); source code is in that repository.

| File | Used for |
|---|---|
| IntelMSR.bin | Intel CPU temperatures, voltage, RAPL power (read-only MSRs) |
| AMDFamily17.bin | AMD Zen CPU temperatures (SMN) and RAPL power |
| LpcIO.bin | Motherboard Super I/O sensor chip (fans, voltages, temperatures) |

They are embedded in Monix.exe and require the PawnIO driver (`winget install namazso.PawnIO`).
