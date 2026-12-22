"""Manual Odoo CSV export. This module never calls Odoo or any network API."""
import csv
import io
import math
import sqlite3
from decimal import Decimal

FORECAST_STAGES = frozenset({"opportunity", "proposal", "won"})
HEADERS = [
    "External ID",
    "Name",
    "Contact",
    "Email",
    "Domain",
    "Profile",
    "Owner",
    "Campaign",
    "Source",
    "Signal Type",
    "Stage",
    "Expected Revenue",
    "Research Cost (USD)",
    "Next Action",
    "Next Action Date",
    "Guard",
    "Release ID",
    "Track ID",
    "Catalogue Number",
    "UPC",
    "ISRC",
]


def _text(value):
    if value is None:
        return ""
    if isinstance(value, (list, tuple)):
        return "; ".join(item for item in (_text(part) for part in value) if item)
    if isinstance(value, dict):
        return ""
    return str(value).strip()


def _safe(value):
    text = "" if value is None else str(value)
    stripped = text.lstrip()
    if stripped.startswith(("=", "+", "-", "@", "\t", "\r")) or text[:1] in ("\t", "\r"):
        return "'" + text
    return text


def _number(value):
    if type(value) is int:
        return str(value) if value >= 0 else ""
    if type(value) is float and math.isfinite(value) and value >= 0:
        return str(int(value)) if value.is_integer() else format(value, ".15g")
    return ""


def _money(micro):
    value = Decimal(micro) / Decimal(1_000_000)
    text = format(value, "f")
    if "." in text:
        text = text.rstrip("0").rstrip(".")
    return text or "0"


def _research_costs(ctx):
    """Return known per-domain costs in USD. Missing or unknown costs stay absent."""
    try:
        rows = ctx.db.execute(
            "SELECT domain, charged_micro FROM research WHERE campaign=?",
            (ctx.campaign,),
        ).fetchall()
    except sqlite3.OperationalError as exc:
        if "no such table" in str(exc).lower():
            return {}
        raise
    totals = {}
    for row in rows:
        domain = str(row[0]) if row[0] is not None else ""
        micro = row[1]
        if domain not in totals:
            totals[domain] = 0
        if totals[domain] is None:
            continue
        if type(micro) is not int or micro < 0:
            totals[domain] = None
        else:
            totals[domain] += micro
    return {domain: _money(total) for domain, total in totals.items() if total is not None}


def _pick(rec, keys, release_keys=()):
    for key in keys:
        text = _text(rec.get(key))
        if text:
            return text
    release = rec.get("release")
    if isinstance(release, dict):
        for key in release_keys:
            text = _text(release.get(key))
            if text:
                return text
    return ""


def export(ctx, records):
    """Build a UTF-8-compatible Odoo opportunity CSV for manual import."""
    costs = _research_costs(ctx)
    rows = []
    for rec in records:
        if not isinstance(rec, dict):
            raise ValueError("invalid account record")
        profile = rec.get("profile", ctx.profile)
        campaign = rec.get("campaign", ctx.campaign)
        if profile != ctx.profile or campaign != ctx.campaign:
            continue
        if profile == "music":
            continue
        status = _text(rec.get("status")).lower()
        if status not in FORECAST_STAGES or rec.get("suppression"):
            continue
        domain = _text(rec.get("domain"))
        email = _text(rec.get("email"))
        guard = ctx.check(domain, email)
        if guard != "clear":
            continue
        contact = _text(rec.get("contact"))
        name = f"{contact} - {domain}" if contact and domain else (contact or domain)
        source = _text(rec.get("source_url")) or _text(rec.get("source"))
        external_id = f"sales-pipeline:{ctx.profile}:{ctx.campaign}:{domain}"
        values = [
            external_id,
            name,
            contact,
            email,
            domain,
            ctx.profile,
            _text(rec.get("owner")),
            ctx.campaign,
            source,
            _text(rec.get("signal_type")),
            status,
            _number(rec.get("expected_value")),
            costs.get(domain, ""),
            _text(rec.get("next_action")),
            _text(rec.get("next_date")),
            guard,
            _pick(rec, ("release_id", "release_key", "release"), ("id", "release_id")),
            _pick(rec, ("track_id", "track_ids", "track"), ("track_id", "track_ids", "tracks")),
            _pick(
                rec,
                ("catalogue_number", "catalog_number", "catalogue", "catalog"),
                ("catalogue_number", "catalog_number", "catalogue", "catalog"),
            ),
            _pick(rec, ("upc",), ("upc",)),
            _pick(
                rec,
                ("isrc", "isrcs", "track_isrc", "track_isrcs"),
                ("isrc", "isrcs", "track_isrc", "track_isrcs"),
            ),
        ]
        row = [
            value if index in (11, 12) else _safe(value)
            for index, value in enumerate(values)
        ]
        rows.append((external_id, row))
    rows.sort(key=lambda item: item[0])
    out = io.StringIO()
    writer = csv.writer(out)
    writer.writerow(HEADERS)
    for _, row in rows:
        writer.writerow(row)
    return out.getvalue()
