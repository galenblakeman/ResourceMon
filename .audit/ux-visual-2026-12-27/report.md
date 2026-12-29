# ResourceMon visual treatment audit

## Scope

One fresh capture of the installed ResourceMon dashboard, reviewed against the current desktop UI implementation.

![Dashboard](01-dashboard.jpg)

## Step 1 — Live monitoring dashboard

Health: Good foundation; visually rich, but hierarchy can be tightened.

### Strengths

- The product already has a distinctive instrument-panel identity rather than a generic card dashboard.
- Resource colors remain consistent between gauges, charts, labels, and table history marks.
- Dense information is organized into three understandable bands: gauges, chart, and activity.
- Screen-reader structure is unusually complete for a custom-painted UI: the captured accessibility tree exposed gauges, chart controls, chart description, filters, and process rows.

### UX and visual risks

- The star field, orbital gauges, glowing traces, amber controls, violet data, and many fine dividers all ask for attention at once.
- Small labels and hairline rules become secondary noise at this density, especially over the textured background.
- The ornamental orbital rings do not encode much additional information, so they use visual energy without improving scanning.
- Selected controls, live state, and alerts need a clearer priority order; they currently share similar glow and accent language.

### Accessibility risks and evidence limits

- Several small labels and muted rules appear low-contrast in the screenshot; exact contrast ratios were not measured.
- Small compact controls may be difficult at high zoom or for motor-impaired users; target sizes and reflow need interactive testing.
- The screenshot cannot verify keyboard focus visibility, reduced-motion behavior, or all theme combinations.

## Recommended direction: precision telemetry

Keep the current space/engineering character, but make effects semantic:

1. Use three depth planes: quiet background, instrument surface, active/alert overlay.
2. Reserve glow for live selection, threshold crossing, and the newest chart edge.
3. Upgrade gauges with useful marks: threshold arc, recent peak tick, and a subtle short-history trail.
4. Give charts major/minor grid hierarchy, a crisp live-edge marker, threshold bands, and a restrained fade under the primary trace.
5. Standardize one frame grammar per theme: brackets, cut corners, edge line, or rail—not several at equal strength.
6. Add brief data-reactive transitions for capture, pause/resume, selection, and threshold changes; support reduced motion and avoid continuous pulsing.
7. Dim background texture beneath dense data regions so texture establishes atmosphere without reducing legibility.

## Suggested order

Start with semantic glow and chart live-edge/threshold treatments, then improve gauge encoding, then consolidate frame grammar. These changes provide the largest perceived upgrade without changing the dashboard's information architecture.
