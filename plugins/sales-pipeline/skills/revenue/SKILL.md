---
name: revenue
description: Track INR targets, cash, direct costs, hours, royalties and separate artist bookings.
---

Read `../../HARNESS.md` first for shared invocation, scope, privacy and safety rules. These shared instructions work in Claude Code and Codex; guide the operator in plain language without requiring command syntax or JSON. Resolve the plugin root two directories above this SKILL.md. Always run unscoped `sales.py workspace` first and resolve plain-language names to a workspace ID yourself; never ask for slugs or scan files. Explicitly selecting or changing workspace in the same session is allowed; no fresh session is required, but keep reports per workspace/profile and never merge raw records. Default to dry mode and `$0` when mode or budget is unspecified. Paid research is supported, including music, when authorized per HARNESS.md. Dates are `YYYY-MM-DD` and months are `YYYY-MM` (local operating day).

Run the scoped sales.py command from ../../HARNESS.md with `--workspace-id ID` in place of `--profile` and `--campaign` (original syntax still works). Use `targets`, `entry` or `revenue` as ACTION with a JSON payload on stdin. Example for one monthly review

```sh
python "<plugin-root>/sales.py" --workspace-id <id> --mode dry --budget 0 revenue -
```

Amounts are exact decimal strings. Only live mode persists a target or entry. Use a stable key for each distinct financial event. Never use binary floating point for money.

## Monthly targets

`targets` sets monthly INR targets for this profile and campaign: revenue target, maximum spend and available hours. Calling it again for the same month replaces the month's targets. Omit the target fields to read one month, or omit everything to list saved months.

Set or replace targets:

```json
{"month":"2027-01","target_inr":"100000.00","max_spend_inr":"20000.00","available_hours":"40"}
```

Read one month:

```json
{"month":"2027-01"}
```

Use nonnegative INR amounts and hours. Before launch, set targets for each workspace/profile separately. Research defaults to free unless an authorized paid plan and ceiling are approved; paid research is supported including music. Spend limits apply to reporting.

## Ledger entries

`entry` records one economic event. Supply an `idempotency_key`; repeating the same key with the same payload returns the existing entry without duplicating it, while reusing a key with different details is rejected. Keep the original currency and `fx_date`; for a non-INR amount supply `fx_rate` or the exact INR value as `amount_inr`. Foreign-currency entries require `fx_date`. `amount_inr` is the exact converted INR value stored with the entry.

Supported kinds are `fee`, `invoice`, `receipt`, `cost`, `royalty`, `booking` and `hours`. A `fee` is an agreed fee, an `invoice` is a billing document, and a `receipt` is cash collected. Only receipts and paid royalties are revenue: never add agreed fees, invoices and payments together as revenue.

Common examples:

```json
{"idempotency_key":"fee-001","kind":"fee","date":"2027-01-06","amount":"50000.00","currency":"INR","fx_date":"2027-01-06","description":"Workshop agreement"}
```

```json
{"idempotency_key":"inv-001","kind":"invoice","date":"2027-01-10","amount":"50000.00","currency":"INR","fx_date":"2027-01-10","description":"Workshop invoice"}
```

```json
{"idempotency_key":"rcpt-001","kind":"receipt","date":"2027-01-15","amount":"100.00","currency":"USD","fx_date":"2027-01-15","fx_rate":"83.25","description":"Collected in USD"}
```

```json
{"idempotency_key":"cost-001","kind":"cost","date":"2027-01-08","amount":"1500.00","currency":"INR","fx_date":"2027-01-08","hours":"3.5","description":"Review time and direct cost"}
```

Set `"deducted": true` on a cost only when it has already been deducted from receipts; it remains visible but is not subtracted twice in contribution. Log time separately with `kind: "hours"` and an `hours` value; hours may also be attached to another entry.

```json
{"idempotency_key":"time-001","kind":"hours","date":"2027-01-09","hours":"2.5","description":"Proposal and review"}
```

### Music royalties (music only)

Music entries are only for profile `music`, and the release ID is always the campaign ID: pass `release` equal to the selected campaign (or omit it to use the campaign). Match distributor statements to release and track identifiers, store, territory and earning period. Keep unsettled royalties pending; only a paid royalty with a `payout_date` counts as revenue, and retrying the same statement or key must not double count it.

Pending royalty:

```json
{"idempotency_key":"stmt-001","kind":"royalty","date":"2027-01-20","amount":"1000.00","currency":"INR","fx_date":"2027-01-20","release":"release-001","status":"pending","statement_id":"ST-001","track":"ISRC-001","store":"Example Distributor","territory":"IN","period":"2027-01"}
```

Settle it later with the same key and `payout_date` (no need to repeat unchanged fields), or send the full entry with `"status":"paid"` and `"payout_date":"2027-01-28"`:

```json
{"idempotency_key":"stmt-001","status":"paid","payout_date":"2027-01-28"}
```

### Optional artist bookings

Artist bookings are optional and run independently of music income. Only activate a booking with `"agreement": true` from the artist. Required fields are `promoter`, `event_date`, `fee`, `travel_costs`, `deposit` and `balance`, plus `currency` and `fx_date` (and `fx_rate` when needed). Supply an explicit `artist` from the configured music roster. Net performance income is fee minus travel costs. Bookings stay separate from music revenue and direct costs.

```json
{"idempotency_key":"booking-001","kind":"booking","artist":"Artist B","agreement":true,"promoter":"Blue Room","event_date":"2027-01-24","date":"2027-01-05","fee":"50000.00","travel_costs":"5000.00","deposit":"15000.00","balance":"35000.00","currency":"INR","fx_date":"2027-01-05"}
```

## Monthly revenue report

`revenue` returns the report for this profile and campaign for one month:

```json
{"month":"2027-01"}
```

The report compares targets with actuals and keeps categories separate:

- `revenue` / `revenue_inr`: cash collected, equal to `receipts` plus `paid_royalties`; fees and invoices are shown separately and never counted as revenue.
- `fees` / `agreed_fees`, `invoices`, `direct_costs`, `deducted_costs`, `costs_not_deducted`: pipeline and cost detail.
- `contribution`: net receipts less direct costs not already deducted; `contribution_per_hour` is `null` when no hours are logged.
- `pending_royalties` / `pending_royalty_payout`: unsettled royalties to keep visible; not revenue until paid with a payout date.
- `bookings`: separate count, fee, travel costs, deposit, balance and net performance income in INR, with individual items.
- `hours`, `remaining_target_inr`, `remaining_spend_inr`, `remaining_hours`: target tracking (unavailable values are `null` when no target is set).
- `entries`: entries attributed to that month; `counts` summarizes kinds.

Store original currency and FX date on every entry. Do not infer a rate or date later, and do not add a store click or visit as a sale.

## Friday and monthly review

1. Read the monthly report and show targets, agreed fees, cash collected, direct costs, hours, pending royalties, bookings and next actions side by side.
2. Treat a settlement as paid only once with its payout date; if a pending royalty is settled, update it with the same key or statement reference so it remains one statement.
3. Review contribution and contribution per hour before choosing where to invest time. With small samples, describe counts and uncertainty rather than over-reading a percentage.
4. Keep bookings separate from music income and exclude bookings and promotional contacts from the forecast.
5. Report each profile separately. For shared or cross-team reporting, produce anonymized per-profile aggregates only: no contact names, promoter names, emails, notes, private links or raw records. Never merge profiles into one total or read a workspace the user did not explicitly select.
6. Stop if scope is ambiguous, a required agreement or field is missing, a release does not match the workspace/campaign, an entry would double count revenue, or a requested report mixes workspaces without explicit selection.
