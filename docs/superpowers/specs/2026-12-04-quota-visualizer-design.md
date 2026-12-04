# Foundry Quota Atlas design

Issue: #1. Dioxus 0.7 web app (dioxus-components, registry rev pinned in Cargo.toml) for browsing Azure AI Foundry quota and usage per model across regions.

## Data

- Input: `az cognitiveservices usage list -l <region>` saved as `public/data/ktpm-<region>.json`, listed in `public/data/manifest.json` (`scripts/update-manifest.sh`). The data is fetched at runtime, so refreshing it needs no rebuild. It's git-ignored because the repo is public and the files carry the subscription ID. Tests use `tests/fixtures/ktpm-testregion.json` (synthetic).
- `name.value` = `Provider.Sku[.model…][.Azure]`. Model names keep their dots; a `.Azure` suffix is a **separate quota** (`variant`), never merged. `gpt4.1*` is normalized to `gpt-4.1*` so the Standard and Batch SKUs line up.
- Scope by SKU: Global (`Global*`, `DeveloperTier`), Data Zone (`DataZone*`), Regional (`Standard`, `ProvisionedManaged`, `Provisioned`), Account (`S0`, `FineTuned`, `AccountCount`).
- Unit from the `localizedValue` prefix: TPM in 1K/6K/10K blocks, RPM, enqueued tokens, PTU, or a plain count. Displayed values are scaled, e.g. 30000 → "30M TPM".

## Observation that shaped the views

In the 2026-12-04 snapshot, every in-use Global (11) and Data Zone (2) quota reports the **same usage in every region**, while limits and availability vary by region. Usage of those SKUs is shared, so summing it across regions overcounts. The matrix therefore shows no cross-region totals. It shows *Offered* (regions with a nonzero limit) and *Peak util*. KPIs and hot spots count distinct quotas, not region rows.

## Views

- Header with a scope legend (tooltips explain each scope), KPI cards, and hot spots (quotas at ≥90% in any region; a click searches for the model).
- Sticky toolbar: multi-term AND search, a scope toggle, region toggles, and switches for "In use only" (keeps whole rows) and "Hide zero quota".
- **Region matrix**: one colour-coded section per scope with a short explanation; rows are model × SKU (× variant) and columns are regions. Each cell shows used/limit with a meter; "—" means not offered. *Best region* names the region with the most headroom, or "any of N" when several tie. Every column sorts; region columns sort by headroom.
- **All quotas**: a flat per-region table; every column sorts. Missing values sort last in both directions.

## Verification

Gates in `tools/agentic/config.sh`: `fmt`, `lint` (clippy, wasm target, `-D warnings`), `test`, `build` (`dx build --platform web --release`). The unit tests cover parsing, classification, units, search, the matrix, sorting, ties, and the `.Azure` regression. A local-only test parses the real snapshot when it's present and asserts the keys are unique. The UI was checked in headless Chrome: search, sort toggling and `aria-sort`, tabs, and the scope and region filters.

## Out of scope

Live Azure calls, auth, history/trends, deployment. (Live calls were added later: see [2026-12-04-live-azure-refresh-design.md](2026-12-04-live-azure-refresh-design.md).)
