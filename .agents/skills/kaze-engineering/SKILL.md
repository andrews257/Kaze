---
name: kaze-engineering
description: "Implement or diagnose Kaze's Rust and Win32 behavior. Use for rendering lifecycle, DPI and hit testing, frame pacing, worker scheduling, device and media integrations, persisted settings, or startup and installer behavior."
---

# Kaze engineering

Read [the project guide](../../../AGENTS.md) for build commands and launch side effects. Trace the affected path through [the window procedure](../../../src/main.rs), [AppState](../../../src/state/mod.rs), and the relevant renderer or integration. For system actions, follow `HitAction` ([actions.rs](../../../src/state/actions.rs)) through `handle_hit_action` to `SystemCommand`, then follow `LiveSnapshot` and `WM_SYSTEM_UPDATE` back to the UI.

## Rendering and input

- Keep the HWND and renderer on the UI thread. Keep DIP layout, the renderer's DPI transform, screen-pixel window bounds, and hit regions consistent. Exercise input after resizing, switching tabs, or changing DPI if those paths are affected.
- Keep compact mode non-activating. Preserve the scoped activation used for text input and the existing collapse and visibility behavior. A modal Win32 or OLE call can pump messages. Release the `RUNTIME` borrow before entering a nested message loop.
- In [GlassRenderer](../../../src/render/mod.rs), pair `BeginDraw` and `EndDraw` and balance clips and transforms on failure paths. If adding device-loss recovery, recreate the HWND render target and its dependent brushes and bitmaps together. Keep app state outside that resource lifecycle and verify hit regions after repaint.
- Before changing pacing or caches, measure the relevant states. Separate idle and hidden work, compact playback, expanded Lyrics, and Stats. Check UI and worker wakeups, frame time, or command latency as appropriate. Preserve lazy polling and asset loading where they already gate work.

## Windows integrations and persisted state

- Keep blocking OS or network calls away from the UI thread. In [the worker](../../../src/sys/worker.rs), a synchronous command can also delay unrelated media polling and commands. Check queue latency and stale results when changing slow operations. Preserve COM apartment ownership and carry plain data or existing snapshot types between threads.
- When touching playback, preserve the SMTC clock, transient-session hold, bounds on lyric nudges, and track identity across art and lyric fetches. Validate pause, resume, and track skip as relevant.
- Keep settings compatible with existing profiles and the Athena migration. Preserve clipboard opt-in, Shelf path-only storage, confirmation for power actions, and the explicit Install action for updates when changing those flows.

Use the nearest existing tests for state, parsing, or storage changes. For Windows behavior, choose focused smoke tests through the normal app entry point and record any hardware or live UI behavior you could not exercise.
