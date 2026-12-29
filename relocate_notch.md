# Relocate Notch — Finalized Concept & Design Spec

A reference design for letting Kaze slide continuously along the top edge of the active monitor, with distinct fluid drag physics for **Top Notch** and **Floating Pill**, plus a minimal **S10-style Corner Punch-Hole** mode.

---

## Core Concept

- **Top-edge only:** Kaze moves horizontally along the **Top** edge of the active monitor (`0.0..=1.0` normalized offset). No left, right, or bottom edge placement — keeps lyrics, notifications, clock, battery, and transport controls horizontal and glanceable with zero layout compromises.
- **Same-monitor only:** Dragging/relocating never transfers Kaze across monitors in multi-monitor setups.
- **Continuous sliding + corner exclusion:** Users can park Kaze anywhere along the top edge outside small reserved corner exclusion zones.
- **Complete corner snap:** Pushing past the corner exclusion boundary crosses a gentle **magnetic detent** and snaps Kaze into the **Top-Left** or **Top-Right** complete corner mode.
- **Standard behavior preserved:** Auto-hide, wake zones (tracking the active position/width), quick-click expand, Shelf drag-out separation, and both **Liquid Glass** and **OLED Black** appearances all continue to work identically. Include a **Reset to Top Center** fallback in tray/settings.

---

## Adaptive Anchor-Preserving Expansion

- When expanded, the compact shell stays anchored where the user placed it.
- If centering the expanded panel would hit a screen edge or corner, it **clamps inside `rcWork`** and shifts inward instead (e.g., near top-left → expands mostly rightward; near top-right → expands mostly leftward).
- Lyrics, media controls, and all 9 expanded tabs keep the exact same horizontal layouts.

---

## Drag Gesture & Shell-Specific Fluid Animations

- **Hold-to-unlock gesture:** Press and hold directly on the compact notch/pill (quick clicks still expand normally; `6 DIP` move hysteresis during charge avoids accidental drags).
  1. **Grace (`0–120 ms`):** Nothing visible yet, so normal clicks never flash.
  2. **Charge glow (`120–600 ms`):** A soft shell-colored/accent glow progressively builds and expands outward around the notch/pill perimeter.
  3. **Snap unlock (`600 ms`):** A crisp micro-pop (`~1.04×` brief pulse + sharp rim flash) unlocks dragging immediately; releasing without moving cancels cleanly back to rest.
- **Pure Direct2D drag pass:** Renders smooth Bézier paths + specular meniscus/rim highlights at full frame rate during the drag (restrained rims in OLED Black, richer specularity in Liquid Glass), handing back cleanly to DWM acrylic/glass once settled.

### Top Notch — “Mercury Surf”
Because the notch is fused to the top bezel, dragging feels like liquid metal/glass surfing along the top edge:
- **Hold → Liquify & Lower:** Subtle downward drop (`+4..6 DIP`), concave top shoulders soften and widen into a liquid **meniscus** hugging `y = 0`, subtle specular sheen sweep.
- **Asymmetric surfing wake (opposite side of motion):**
  - Moving **right:** the **left** top shoulder stretches backward into a tapered liquid wake clinging to the top edge; the **right** side bunches into a steeper bow wave.
  - Moving **left:** exact mirror.
- **Dynamic shear & sag:** Top base stays locked to the screen edge while the bottom rim lags slightly behind the cursor and sags subtly with speed.
- **Reversal & corner bump:** Rapid reversals curl the wake smoothly to the opposite side; hitting the corner exclusion limit causes a brief viscous **squash** before either resting or popping through the magnetic detent into Corner Punch-Hole mode.
- **Release & settle:** Trailing wake snaps back in with a soft damped overshoot, lifting smoothly to resting height and tightening into crisp notch geometry.

### Floating Pill — “Tethered Gel Droplet”
Because the pill floats below the top edge, it gets its own unattached physics combining **Zero-G Gel Droplet** + **Tethered Buoy**:
- **Grab lift:** Gently pops up (`~1.03–1.05×` scale) with a softer, slightly deeper shadow underneath.
- **Elastic glass tether:** A whisper-thin translucent/glass thread links the pill's top center to an anchor point along the top screen edge.
- **Squash, stretch & pendulum swing:** As you drag horizontally, the leading edge pulls ahead and the trailing edge lags behind (spring-driven capsule deformation), the tether angles backward, and the pill swings gently on a damped pendulum with a subtle banking tilt (`~2–4°`).
- **Release & settle:** The pill swings cleanly back upright beneath the anchor with a subtle viscous wobble while the tether dissolves into a faint shimmer.

---

## Complete Corner Mode — “S10 Punch-Hole”

- **Pill-only:** Snapping into the complete **Top-Left** or **Top-Right** corner always uses the **Floating Pill** style (even when Top Notch is selected globally), keeping the corner footprint tiny, symmetrical, and unobtrusive near Windows' top-right `×` close button.
- **Idle state:** Collapses to a compact **Samsung S10-style circular punch-hole dot** with a **hairline battery ring** around its circumference.
- **Hover state:** Extends horizontally **inward** (top-left → rightward; top-right → leftward) into the standard compact pill showing **time and battery** — reusing the existing compact pill layout directly.
- **Active state (media, lyrics, live notifications):** Blooms horizontally inward into the normal compact pill so lyrics, album art, and controls stay completely readable.
- **Expanded state:** Morphs inward and downward into the full expanded panel, clamped to `rcWork`.
- **Auto-hide & wake:** Follows the exact same auto-hide timer and wake rules as the center notch, with the wake zone anchored to the active corner.

---

## Tuned Defaults & Geometry (DIP)

- **Hold-to-unlock timing:** `120 ms` silent grace → `480 ms` growing glow (`600 ms` total to snap unlock), `6 DIP` move hysteresis during charge, `1.04×` snap pulse on unlock. *(All kept as single constants for easy live tuning.)*
- **Corner exclusion margin:** `56 DIP` from the left/right screen edges for the sliding range.
- **Expanded panel edge padding:** `12 DIP` inset from `rcWork` bounds when shifting/clamping inward.
- **Magnetic corner detent:** Drag `18 DIP` past the exclusion stop (or press into it for `180 ms`) to snap into Complete Corner Punch-Hole mode; pull `22 DIP` inward to detach back onto the sliding top edge.
- **S10 Corner Punch-Hole:**
  - **Diameter:** `24 DIP` circular pill (full capsule radius `height / 2` when blooming horizontally inward).
  - **Corner tuck padding:** `6 DIP` from top edge, `8 DIP` from side edge. *(Note: in Top-Right, this sits over the outer edge of maximized Windows caption `×` buttons; users can auto-hide or use Top-Left / Reset to Top Center when preferred.)*
  - **Battery hairline ring:** `1.5 DIP` stroke inset `1.5 DIP` from the outer rim (faint `0.16` track, clean battery level arc; restrained luminance in OLED Black).
- **Floating Pill drag guide rail:** `1 DIP` hairline centered at resting pill `y`, `0.18` opacity (Liquid Glass) / `0.12` (OLED Black), fading softly out at the corner exclusion stops.
- **Settings persistence:** Store anchor mode (`Edge` / `CornerLeft` / `CornerRight`) and normalized `offset: f32` (default `0.5` = top center), keeping existing profiles backward-compatible.
