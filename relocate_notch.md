# Relocate Notch — Concept & Design Idea

A high-level concept doc for letting Kaze move around the screen edges. Written as a reference to pick back up and design/implement later.

---

## Core Concept

Instead of being locked to top-center, Kaze can be relocated along **3 edges** of the active monitor:

- **Top**, **Left**, and **Right** edges are allowed.
- **No bottom edge** (avoids Windows taskbar clutter and awkward upside-down layout).
- **Stays on the current monitor** — dragging/relocating never transfers Kaze across monitors in multi-monitor setups.

This is **snap-and-place**, not free-floating in the middle of the screen.

---

## Positioning & Expansion Rules

- **Continuous along each edge:** The notch can sit anywhere along Top, Left, or Right using a normalized offset (`0.0..=1.0`), rather than only fixed left/center/right stops.
- **Corner exclusion:** Reserve a small zone at each corner so the notch never sits jammed into the very corners of the screen.
- **Anchor-preserving expansion:** When expanded, the compact pill stays where you placed it. If centering the expanded panel would collide with a corner, edge, or taskbar, it **clamps inside the monitor's work area (`rcWork`)** and shifts inward instead (for example, near top-left → expands mostly to the right; near bottom-right → expands mostly upward).

---

## Gesture & “Magnetic Venom Fluid” Animation

- **Gesture:** **Hold and pull** directly on the compact notch (quick clicks still expand it as usual).
- **Tear-off feel:** While pulling, render a temporary transparent drag overlay bounded to the current monitor. Visually, the notch behaves like liquid:
  1. An **edge puddle** anchored where the notch was.
  2. A **cursor blob** following the mouse with a slight spring lag.
  3. A stretchy **Bézier liquid neck** connecting them that thins as you pull and **snaps** cleanly past a break threshold with recoil.
- **Magnetic pre-stick:** As the cursor nears any valid edge (`Top`, `Left`, `Right`), a new fluid puddle swells on that edge and reaches a tendril out toward the cursor *before* you release.
- **Drop:** Release inside a magnetic zone to pull the blob in and morph into the notch at that spot. Release in open space to snap back to the previous edge.

During the drag itself, the fluid is pure Direct2D tint + specular meniscus highlight (smooth and sharp), then hands back to normal DWM acrylic/glass once snapped.

---

## Side-Edge UI Direction (Left / Right)

- **Compact state:** A slim vertical capsule hugging the snapped edge, showing only high-signal status (art, focus dot, live activity, tiny page dots).
- **Expanded state:** Keep the **existing horizontal tab body** rather than rewriting all 9 tabs into narrow vertical layouts.
- **Vertical icon rail:** When snapped Left or Right, move the 9 tab entries (`Controls`, `Lyrics`, `Today`, `Stats`, `Clipboard`, `Apps`, `Shelf`, `Wallpaper`, `Power`) into a slim vertical **icon rail** along the outer snapped edge.
  - No rotated vertical text.
  - **macOS Dock-style glass bump on hover:** Scrubbing over an icon raises the rail's own glass edge outward as a smooth curved bump/lens, gently scaling neighboring icons and revealing the tab name inside the raised glass.
  - The bump slightly overlaps the panel margin instead of reflowing the tab body, keeping the layout steady.

---

## Open Details to Decide Later

- Exact **hold vs. pull** timing and “liquify” micro-pulse cue before tearing off.
- Exact **corner exclusion margin** and breathing gap from the taskbar.
- How **Lyrics mode** behaves in the narrow vertical compact pill on Left/Right (e.g., art/waveform only until expanded vs. a sideways lyric peek).
- Subtle interactions to keep tidy: **Shelf drag-out** vs. notch tear-off, **auto-hide wake zones** following the active edge, and a **Reset to Top Center** fallback in the tray/settings.
