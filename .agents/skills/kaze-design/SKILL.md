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
2. **Stretchy selection pills (segmented controls, tabs, toggles):** Use `StretchyPill` from [state/animation.rs](../../../src/state/animation.rs) inside a single sunken container (`draw_sunken_field`) rendered with `draw_selection_pill`. Do not move a fixed-width pill with a single spring: the **leading edge** moving toward the target uses the stiffer/faster spring (`SELECTION_LEAD_STIFFNESS` / `SELECTION_LEAD_DAMPING`) while the **trailing edge** uses the softer spring (`SELECTION_TRAIL_STIFFNESS` / `SELECTION_TRAIL_DAMPING`), so the pill stretches organically in the direction of motion and settles cleanly — including on rapid mid-flight reversals.
3. Trace the visible geometry and interaction together. [The shell](../../../src/render/shell.rs) and tab renderers emit hit regions while drawing. When moving a control, verify its hit region, clip, hover and pressed states, and any keyboard or focus behavior. Check transitions for stale or invisible targets.
4. Pick cases that expose the change. For shared styling, compare both appearances against light and dark desktop backgrounds. For shell geometry, check Top Notch and Floating Pill and a higher DPI scale. For dynamic content, check its idle, active, and unavailable states as applicable. Use matched track, playback position, and backdrop for before-and-after captures when possible.

Report what you saw in the running app and what you assessed from the source or existing screenshots.
