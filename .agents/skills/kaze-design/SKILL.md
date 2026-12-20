---
name: kaze-design
description: "Design or review Kaze's native Windows overlay UI. Use for changes to the compact notch, expanded tabs, Liquid Glass and OLED Black, typography, layout, media visuals, motion, or control discoverability."
---

# Kaze design

Read [the project guide](../../../AGENTS.md). Start with the affected view and the corresponding [baseline screenshots](../../../docs/screenshots/). Use the screenshots as references for visual intent and inspect the live app when judging compositing or motion.

## Keep Kaze recognizable

- The compact notch is for glanceable information. Keep the idle clock and battery readable, and protect the space needed for album art, the current line, and media transport in the playing state. The expanded panel can carry the denser controls.
- Preserve the character of both appearances. Liquid Glass uses smoked translucency, layered surfaces, and restrained rims. OLED Black uses a black shell and quieter chrome, with room for the existing media glow in Lyrics.
- Preserve accent precedence from `AppState`. Available album art drives the accent while a media session is active, including pause. Wallpaper color supplies the configured idle accent when available, with the user's selected color as fallback. Keep essential text readable even when the source accent is dark or saturated.
- In Lyrics, keep the current line dominant and nearby lines readable. Check Stacked and Split where relevant, including long wrapped lines, loading, missing lyrics, and track skips.

## Work with the existing renderer

1. Start with [theme tokens and metrics](../../../src/theme.rs) for shared color, text hierarchy, and geometry. Use [GlassRenderer](../../../src/render/mod.rs) helpers, DirectWrite formats, and [native icons](../../../src/render/icons.rs) where they fit. Change shared tokens when the intended effect is shared across views.
2. Trace the visible geometry and interaction together. [The shell](../../../src/render/shell.rs) and tab renderers emit hit regions while drawing. When moving a control, verify its hit region, clip, hover and pressed states, and any keyboard or focus behavior. Check transitions for stale or invisible targets.
3. Pick cases that expose the change. For shared styling, compare both appearances against light and dark desktop backgrounds. For shell geometry, check Top Notch and Floating Pill and a higher DPI scale. For dynamic content, check its idle, active, and unavailable states as applicable. Use matched track, playback position, and backdrop for before-and-after captures when possible.

Report what you saw in the running app and what you assessed from the source or existing screenshots.
