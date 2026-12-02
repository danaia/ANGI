# ANGI and Ubuntu on Raspberry Pi

December 1, 2026

**ANGI is competitive as a lightweight desktop and agent workstation for a
small Pi.** The current image runs a full ANGI session on a 1 GB Pi 4 with about
194 MiB of system memory in use. Its desktop has room to improve under heavier
rendering. Ubuntu has the stronger general-purpose software and maintenance
ecosystem. A same-board test is still needed to compare the speed of the two
systems directly.

## Measured ANGI results

The live system was a Raspberry Pi 4 Model B Rev 1.5 running Linux 6.12.61-v8
with the December 1 desktop update. The display benchmarks came from an earlier
session on the same Pi 4, with the Agent Angi animation fix installed.

| Measurement | Result | Scope |
| --- | ---: | --- |
| Signed-in memory in use | 193–194 MiB | Six samples over 15 seconds using `MemTotal − MemAvailable`. Linux reported 906 MiB total and no swap configured. |
| Desktop process resident memory | 64 MiB | One process snapshot. This memory is part of the system total. |
| Root filesystem used | 853 MiB | Live SD installation on the expanded root filesystem. |
| USB recovery SSH readiness | 6.12 s | This boot’s marker, from Linux startup to the SSH listener and USB recovery address. |
| Agent Angi window drag, expanded | 39.6–39.9 HDMI updates/s, 34 ms p95 gap | Three runs on 1080p at 60 Hz. |
| Agent Angi window drag, collapsed | 60.0 HDMI updates/s, 17 ms p95 gap | Two runs on the same display. |
| Settings title drag on the Dashboard | 29.5–29.6 HDMI updates/s, 38–41 ms p95 gap | Three runs on the same display. |

The drag harness replayed the pointer at 120 messages per second and sampled
HDMI framebuffer changes for the middle 5.5 seconds of each drag. The p95
figure is a frame-update gap. The USB readiness measurement excludes firmware
startup, host USB enumeration and time to the usable desktop. [Window drag
method](google-news-window-drag.md) · [Boot readiness definition](../system.md)

The Agent Angi animation fix reduced settled idle frame updates from
39.8 to 2.5 per second and median V3D render-engine activity from 96.7% to 7.5%.
The expanded Agent window still reached about 97% render-engine activity
during a drag. Low system memory use and smooth dragging are separate
performance characteristics.

## How Ubuntu compares

| Use case | Comparison |
| --- | --- |
| Desktop on a 1 GB Pi 4 | ANGI’s signed-in session fits the board we tested. Canonical lists 4 GB RAM and 16 GB storage as the minimum for its current Raspberry Pi Ubuntu Desktop LTS image. That specification establishes the supported hardware baseline. |
| Agent-assisted development | ANGI bundles the Agent Angi workflow, OpenCode, Herdr, an embedded web browser, and Tailscale integration for an external LM Studio server. Its own system services expose status and controls to agents. End-to-end task time still depends on the model host, network and the local build workload. |
| General-purpose desktop or server | Ubuntu has APT repositories, extensive application choices, and a published LTS security maintenance schedule. ANGI provides a curated Buildroot image and component-level development updates. End-user system image installation and rollback remain development work in the documented update workflow. |
| Headless and appliance workloads | Ubuntu Server is the relevant headless baseline. Ubuntu Core is the relevant appliance baseline for update and recovery comparisons. ANGI’s memory results give us a starting point for those tests. |

[Canonical Raspberry Pi images and requirements](https://ubuntu.com/download/raspberry-pi) · [Ubuntu package and maintenance lifecycle](https://ubuntu.com/about/release-cycle) · [Ubuntu Core updates](https://documentation.ubuntu.com/core/explanation/cve-remediation/) · [ANGI agent workflows](../agent-swarm.md) · [ANGI system update status](../system.md)

## Published benchmark references

- A published Raspberry Pi 4 report uses Ubuntu 24.04 with Sysbench and STREAM
  to test CPU throughput and memory bandwidth. Its workloads are a starting
  point for a repeatable comparison. [Pi 4 Ubuntu benchmark report](https://roboticsdojo.substack.com/p/raspberry-pi-4-benchmark-report)
- A published study reports Pi 4 and Pi 5 CPU, Ethernet, storage and cluster
  results. Its Hadoop and Spark experiments use Ubuntu Server 23.10 on 8 GB
  boards. The dataset is useful for understanding how hardware generation and
  storage affect results. [Pi 4 and Pi 5 performance study](https://pmc.ncbi.nlm.nih.gov/articles/PMC12864792/)

These sources contain Ubuntu or hardware measurements. They give no ANGI
comparison score.

## What a head-to-head should measure

Use the same 4 GB or 8 GB Pi 4 for ANGI and Ubuntu Desktop 26.04 LTS so both
run within their supported memory range. Keep storage type and model,
power supply, cooling, 1080p60 display mode and network fixed. Run an
additional ANGI versus Ubuntu Server comparison for a headless workload.

1. Measure power-on to a usable desktop or reachable SSH, settled memory,
   and system storage used after setup.
2. Record frame pacing while dragging a terminal and a browser at the same
   size. Load the same local test page and measure browser startup separately.
3. Use the same benchmark binaries and options for single-core and all-core
   CPU throughput, storage I/O and Ethernet throughput.
4. Run the same agent task with the same model, prompt, source checkout and
   test command. Record time to a passing patch, peak memory and completion
   rate. Repeat cold and warm builds separately.

The most meaningful current claim is that ANGI delivers an integrated desktop
and agent environment within a small memory budget. A matched test would show
how much of that advantage carries over to desktop responsiveness and real
workloads.
