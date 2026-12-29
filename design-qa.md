**Comparison target**

- Source visual truth:
  - `C:\Users\Owner\.codex\generated_images\01a2bb26-ae6c-7893-9c9c-b064faab4b32\exec-784507e1-6445-4f2f-bba8-506e80782c2e.png` (Quantum Columns)
  - `C:\Users\Owner\.codex\generated_images\01a2bb26-ae6c-7893-9c9c-b064faab4b32\exec-bc98b5d9-cbbf-4875-8c86-d4b7d63767a7.png` (Vector Cells)
  - `C:\Users\Owner\.codex\generated_images\01a2bb26-ae6c-7893-9c9c-b064faab4b32\exec-d90bf903-5fa1-4f67-8c64-b3c45597d0d7.png` (Pulse Ribbons)
- Implementation screenshots:
  - `docs/images/theme-quantumcolumns.png`
  - `docs/images/theme-vectorcells.png`
  - `docs/images/theme-pulseribbons.png`
- Combined comparison: `C:\Users\Owner\.codex\visualizations\2026\12\28\01a2bb26-ae6c-7893-9c9c-b064faab4b32\design-comparison-final.png`
- Viewport and state: native Windows app, 1100 × 639 content pixels, activity panel collapsed, two-minute overlay chart, live readings, theme-owned gauge position and style.
- Density normalization: each generated source was resampled to 1100 × 639 and placed beside the native 1100 × 639 capture at 1:1 output density. The combined comparison is 2200 × 1917 pixels, with one source/implementation pair per row.

**Full-view comparison evidence**

- Quantum Columns preserves the requested left telemetry wall, containment-beam metaphor, cut frames, star field, cyan/violet palette and chart-first hierarchy. ResourceMon's responsive side layout uses two instrument columns rather than the mock's six narrow columns so values and names stay readable in the real minimum tile width.
- Vector Cells preserves the full-width lead CPU instrument, five compact supporting instruments, connected angular cell lattice, peak locator, stepped chart and spectral palette.
- Pulse Ribbons preserves three gauges on each side of the chart, amplitude-shaped signal paths, current and peak nodes, hatched limit zone, brackets and restrained glow.
- Existing title/menu controls, chart actions, time ranges and activity navigation remain in their native ResourceMon locations and retain their working semantics.

**Focused region comparison evidence**

- Gauge readouts were inspected at native size in each final screenshot. Names, current values, secondary readings, peak marks and empty tracks remain distinguishable. Quantum secondary readings occupy their own full-width row after the first comparison exposed truncation.
- Vector lattice detail was inspected separately at lead-gauge and compact-gauge widths. The final version adds connecting rails and scales cell size with available height, so the lead row no longer reads as unrelated floating hexagons.
- Pulse current nodes, hollow peak nodes and hatched limit zones remain visible in both side columns without colliding with values or details.

**Required fidelity surfaces**

- Fonts and typography: bundled Exo, Oxanium and Saira faces match the technical direction; tabular values retain ResourceMon's fitted-number behavior. No clipping is visible in the final captures.
- Spacing and layout rhythm: each concept uses its intended top, left or both-sides arrangement while respecting the native chart and activity minimums. Persistent controls remain visible at 1100 × 639.
- Colors and visual tokens: each theme has an independent palette, track, focus, warning and critical token. The warning amber was moved farther from resource colors after the theme safety test found insufficient perceptual separation.
- Image quality and asset fidelity: all gauges are native vector primitives and remain sharp at the capture density. The subtle star layer uses ResourceMon's existing bounded theme renderer; no raster placeholder or stretched asset is present.
- Copy and content: all visible labels are existing ResourceMon copy. The six new user-facing names were added to every translation catalog; no speculative feature copy was introduced.
- Accessibility and interaction: the themes use existing accessible widgets, focus behavior and screen-reader labels. Theme/gallery selection, every gauge side, every window size, alert colors and all chart palettes are covered by passing tests.

**Comparison history**

- Pass 1 findings:
  - [P2] Quantum secondary readings were cramped beside the containment column and could truncate.
  - [P2] The full-width Vector lead gauge had isolated cells with too little connective structure.
  - [P2] Quantum, Vector and Pulse warning colors were too close to one of their resource colors; the automated theme assertion caught this before handoff.
- Fixes:
  - Moved Quantum details into a dedicated full-width row.
  - Added a connecting lattice rail and height-aware cell sizing to Vector Cells.
  - Changed all three warning tokens to a distinct orange and reran the semantic-color assertion.
- Post-fix evidence: the final combined comparison shows readable Quantum details and a coherent Vector lattice; `every_theme_colors_a_gauge_that_is_almost_full` passes.

**Findings**

- No actionable P0, P1 or P2 mismatch remains. The implementations intentionally use ResourceMon's responsive native layout rather than copying the mockups' fixed panel widths.

**Follow-up polish**

- [P3] Quantum Columns could gain optional threshold hatching inside the full-height side instruments when the dashboard layout later supports one uninterrupted six-column telemetry bank.

**Verification**

- `cargo fmt --all -- --check`: passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: passed.
- `cargo test --workspace`: passed in the final native-access run (ignored measurement and password-store tests remained ignored as designed).
- `cargo deny check`: passed.
- Native release screenshots captured from `target/theme-qa/release/resourcemon-desktop.exe` at 1100 × 639.

The baseline passed its original scope. The gauge fidelity refinement below supersedes that comparison.

## Gauge fidelity refinement · 28 December 2026

The native Windows app used live readings, its default gauge arrangement for each theme, and a two-minute overlay chart.
The selected mockups listed above were resampled from 1645 × 956 (Pulse), 1646 × 956 (Vector) and 1644 × 957 (Quantum)
to the 1100 × 639 native capture size. Each comparison places the mockup on the left and ResourceMon on the right at that
size. The mockups use illustrative readings. Scale and marker positions in the app follow the live readings.

Final captures are in `docs/images/theme-pulseribbons.png`, `docs/images/theme-vectorcells.png` and
`docs/images/theme-quantumcolumns.png`. The comparison images, focused crops and 600 × 479 captures are in
`C:\Users\Owner\.codex\visualizations\2026\12\28\01a2bb26-ae6c-7893-9c9c-b064faab4b32\gauge-refinement`.
The full views are named `<theme>-comparison.png`, the focused views `<theme>-gauges.png` and the minimum-size captures
`narrow/theme-<theme>.png`.

| Gauge | Baseline finding | Revision and final evidence |
| --- | --- | --- |
| Pulse Ribbons | A stroked wave and open side rails missed the mockup's filled instrument. | The comparison shows filled ribbons with chamfered cards, detail above the band, scale ticks below, and separated peak and current markers. Narrow tiles split detail onto two lines. |
| Vector Cells | A single loose row of cells under the lead number flattened the hierarchy. | The lead value sits beside a larger branching lattice. Supporting tiles have one short linked row. A stronger outline identifies the value, a dashed outline identifies the peak and a separate diamond handles ties. |
| Quantum Columns | Short meters in a grid missed the tall side-by-side bank. The first minimum-size capture also showed clipped current values. | At the mockup size all six instruments share the left bank, with a wider lead column, distinct value and peak diamonds, and percent warning bands. At 600 × 479 the readouts move above short beams and remain visible. The rate column shows its own scale and has no arbitrary warning band. |

The full views confirm that the chart and activity controls remain usable beside or below the gauges. The focused crops
show crisp live vector shapes, readable values with the bundled display fonts, stronger grouping and contrasting marker
shapes. Numeric scale and secondary text use the native font and existing formatting. Long values may omit the redundant
beam tag when it would crowd the column. The softer glow, themes' existing resource colors and compact native controls
account for the remaining visible differences. No screen-reader session was performed. Existing interface tests cover
focus and labels, and the new layout test covers the Quantum bank's width and settings fallbacks.

Formatting, workspace Clippy, workspace tests and dependency policy passed on Windows. Three existing tests stayed ignored.

final result: passed
