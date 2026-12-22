"""Local finance targets and ledger. The caller owns the transaction and profile boundary."""
import hashlib
import json
import re
from datetime import date, datetime
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP

CENT = Decimal("0.01")
ZERO = Decimal("0.00")

KIND_ALIASES = {
    "fee": "fee", "agreed_fee": "fee", "contract": "fee", "signed_contract": "fee",
    "signed_agreement": "fee", "agreement_fee": "fee",
    "invoice": "invoice", "invoiced": "invoice", "bill": "invoice",
    "receipt": "receipt", "payment": "receipt", "payment_received": "receipt",
    "cash": "receipt", "cash_received": "receipt", "collected": "receipt",
    "revenue": "receipt", "income": "receipt", "sale": "receipt", "download": "receipt",
    "purchase": "receipt",
    "cost": "cost", "expense": "cost", "spend": "cost", "direct_cost": "cost",
    "purchase_cost": "cost", "outflow": "cost",
    "royalty": "royalty", "royalties": "royalty", "payout": "royalty",
    "royalty_payout": "royalty", "statement": "royalty", "distributor": "royalty",
    "streaming": "royalty", "streaming_royalty": "royalty",
    "booking": "booking", "performance": "booking",
    "show": "booking", "gig": "booking", "live_booking": "booking",
    "hours": "hours", "time": "hours", "time_log": "hours", "labor": "hours",
    "labour": "hours", "work_hours": "hours",
}

TARGET_KEYS = {
    "target": ("target_inr", "revenue_target_inr", "revenue_inr", "target",
               "revenue_target", "target_revenue_inr", "target_amount_inr"),
    "spend": ("max_spend_inr", "spend_cap_inr", "spend_inr", "max_spend",
              "spend_cap", "spend_limit", "spend_limit_inr", "spend_target_inr",
              "budget_inr"),
    "hours": ("available_hours", "hours", "capacity_hours", "hours_available"),
}

KEY_FIELDS = ("idempotency_key", "entry_id", "key", "id", "request_id")
STATEMENT_FIELDS = ("statement_id", "statement_ref", "statement", "external_id",
                    "source_id", "statement_reference")
PAYOUT_FIELDS = ("payout_date", "settlement_date", "payout_on")
FX_DATE_FIELDS = ("fx_date", "conversion_date", "exchange_date", "converted_date", "rate_date")
FX_RATE_FIELDS = ("fx_rate", "exchange_rate", "rate", "inr_rate")
AMOUNT_INR_FIELDS = ("amount_inr", "inr_amount", "inr", "amount_inr_rupees")
HOURS_FIELDS = ("hours", "hours_worked", "duration_hours", "time_hours", "hours_logged")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def setup(db):
    db.execute("""CREATE TABLE IF NOT EXISTS finance_targets (
        profile TEXT NOT NULL,
        campaign TEXT NOT NULL,
        month TEXT NOT NULL,
        target_inr TEXT NOT NULL,
        max_spend_inr TEXT NOT NULL,
        hours TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (profile, campaign, month))""")
    db.execute("""CREATE TABLE IF NOT EXISTS finance_entries (
        profile TEXT NOT NULL,
        campaign TEXT NOT NULL,
        entry_id TEXT NOT NULL,
        kind TEXT NOT NULL,
        month TEXT NOT NULL,
        entry_date TEXT NOT NULL,
        statement_ref TEXT,
        status TEXT NOT NULL,
        record TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (profile, campaign, entry_id))""")
    db.execute("""CREATE INDEX IF NOT EXISTS finance_entries_scope
        ON finance_entries(profile, campaign, month)""")


def _get(data, keys, default=None):
    for key in keys:
        if key in data and data[key] is not None:
            return data[key]
    return default


def _has(data, keys):
    return any(key in data for key in keys)


def _text(value, name, max_length=500):
    require(isinstance(value, str), f"invalid {name}")
    text = value.strip()
    require(bool(text) and len(text) <= max_length and text.isprintable(), f"invalid {name}")
    return text


def _optional_text(data, keys, name, max_length=500):
    value = _get(data, keys)
    if value is None:
        return None
    if isinstance(value, str) and not value.strip():
        return None
    return _text(value, name, max_length)


def _date(value, name="date"):
    if isinstance(value, datetime):
        value = value.date()
    if isinstance(value, date):
        return value.isoformat()
    require(isinstance(value, str) and re.fullmatch(r"\d{4}-\d{2}-\d{2}", value), f"invalid {name}")
    try:
        parsed = date.fromisoformat(value)
    except ValueError as exc:
        raise ValueError(f"invalid {name}") from exc
    require(parsed.isoformat() == value, f"invalid {name}")
    return value


def _month(value):
    require(isinstance(value, str) and re.fullmatch(r"\d{4}-(0[1-9]|1[0-2])", value), "invalid month")
    require(1 <= int(value[:4]) <= 9999, "invalid month")
    return value


def _today(ctx):
    value = getattr(ctx, "today", None)
    if isinstance(value, datetime):
        return value.date()
    if isinstance(value, date):
        return value
    if isinstance(value, str):
        return date.fromisoformat(_date(value, "today"))
    raise ValueError("ctx.today required")


def _decimal(value, name):
    require(value is not None and not isinstance(value, bool), f"invalid {name}")
    try:
        if isinstance(value, Decimal):
            result = value
        elif isinstance(value, int):
            result = Decimal(value)
        elif isinstance(value, float):
            require(value == value and value not in (float("inf"), float("-inf")), f"invalid {name}")
            result = Decimal(str(value))
        elif isinstance(value, str):
            text = value.strip()
            require(bool(text), f"invalid {name}")
            result = Decimal(text)
        else:
            raise ValueError(f"invalid {name}")
    except InvalidOperation as exc:
        raise ValueError(f"invalid {name}") from exc
    require(result.is_finite(), f"invalid {name}")
    return result


def _money(value, name, positive=False):
    result = _decimal(value, name)
    require(result >= 0, f"invalid {name}")
    if positive:
        require(result > 0, f"invalid {name}")
    return result.quantize(CENT, rounding=ROUND_HALF_UP)


def _signed_money(value, name):
    result = _decimal(value, name)
    return result.quantize(CENT, rounding=ROUND_HALF_UP)


def _rate(value, name="fx_rate"):
    result = _decimal(value, name)
    require(result > 0, f"invalid {name}")
    return result


def _plain(value):
    text = format(Decimal(value).normalize(), "f")
    return "0" if text in ("-0", "") else text


def _fmt_money(value):
    result = Decimal(value).quantize(CENT, rounding=ROUND_HALF_UP)
    if result == 0:
        result = ZERO
    return f"{result:.2f}"


def _fmt_qty(value):
    result = Decimal(value).quantize(CENT, rounding=ROUND_HALF_UP)
    if result == 0:
        result = ZERO
    return f"{result:.2f}"


def _currency(value):
    text = _text(value, "currency").upper()
    require(bool(re.fullmatch(r"[A-Z]{3}", text)), "invalid currency")
    return text


def _kind(value):
    require(isinstance(value, str), "invalid kind")
    raw = value.strip().lower().replace("-", "_").replace(" ", "_")
    require(raw in KIND_ALIASES, "unknown entry kind")
    return KIND_ALIASES[raw]


def _hours(data, required=False):
    raw = _get(data, HOURS_FIELDS)
    if raw is None:
        require(not required, "hours required")
        return None
    return _money(raw, "hours", positive=required)


def _scope(ctx):
    profile = getattr(ctx, "profile", None)
    campaign = getattr(ctx, "campaign", None)
    require(isinstance(profile, str) and profile.strip(), "profile required")
    require(isinstance(campaign, str) and campaign.strip(), "campaign required")
    return profile, campaign


def _target_output(row):
    target, spend, hours = row["target_inr"], row["max_spend_inr"], row["hours"]
    return {
        "month": row["month"],
        "target_inr": target,
        "revenue_target_inr": target,
        "target": target,
        "max_spend_inr": spend,
        "spend_cap_inr": spend,
        "spend_inr": spend,
        "available_hours": hours,
        "hours": hours,
    }


def _targets(ctx, data):
    profile, campaign = _scope(ctx)
    db = ctx.db
    month_raw = _get(data, ("month", "period"))
    setting = any(_has(data, keys) for keys in TARGET_KEYS.values())
    if month_raw is None:
        if not setting:
            rows = db.execute(
                "SELECT * FROM finance_targets WHERE profile=? AND campaign=? ORDER BY month",
                (profile, campaign)).fetchall()
            return {"targets": [_target_output(row) for row in rows]}
        raise ValueError("month required")
    month = _month(month_raw)
    if not setting:
        row = db.execute(
            "SELECT * FROM finance_targets WHERE profile=? AND campaign=? AND month=?",
            (profile, campaign, month)).fetchone()
        require(row is not None, "No targets for month")
        return _target_output(row)
    raw = {name: _get(data, keys) for name, keys in TARGET_KEYS.items()}
    require(all(value is not None for value in raw.values()),
            "target_inr, max_spend_inr and available_hours required")
    target = _money(raw["target"], "target_inr")
    spend = _money(raw["spend"], "max_spend_inr")
    hours = _money(raw["hours"], "available_hours")
    today = _today(ctx).isoformat()
    db.execute("""INSERT INTO finance_targets
        (profile, campaign, month, target_inr, max_spend_inr, hours, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(profile, campaign, month) DO UPDATE SET
        target_inr=excluded.target_inr, max_spend_inr=excluded.max_spend_inr,
        hours=excluded.hours, updated_at=excluded.updated_at""",
        (profile, campaign, month, _fmt_money(target), _fmt_money(spend),
         _fmt_qty(hours), today))
    row = db.execute(
        "SELECT * FROM finance_targets WHERE profile=? AND campaign=? AND month=?",
        (profile, campaign, month)).fetchone()
    return _target_output(row)


def _conversion(data, currency, amount, default_date):
    fx_date_raw = _get(data, FX_DATE_FIELDS)
    if fx_date_raw is None:
        if currency != "INR":
            raise ValueError("fx_date required for foreign currency")
        fx_date = default_date
    else:
        fx_date = _date(fx_date_raw, "fx_date")
    rate_raw = _get(data, FX_RATE_FIELDS)
    inr_raw = _get(data, AMOUNT_INR_FIELDS)
    if currency == "INR":
        if rate_raw is not None:
            rate = _rate(rate_raw)
            require(rate == Decimal(1), "INR fx_rate must be 1")
        else:
            rate = Decimal(1)
        if inr_raw is not None:
            given = _money(inr_raw, "amount_inr")
            require(given == amount, "amount_inr must match INR amount")
        return fx_date, _plain(rate), amount
    if rate_raw is not None:
        rate = _rate(rate_raw)
        converted = (amount * rate).quantize(CENT, rounding=ROUND_HALF_UP)
        if inr_raw is not None:
            given = _money(inr_raw, "amount_inr")
            require(given == converted, "amount_inr must match amount times fx_rate")
        return fx_date, _plain(rate), converted
    if inr_raw is not None:
        converted = _money(inr_raw, "amount_inr")
        rate = (converted / amount).quantize(Decimal("0.00000001"), rounding=ROUND_HALF_UP)
        return fx_date, _plain(rate), converted
    raise ValueError("fx_rate or amount_inr required for foreign currency")


def _booking_conversion(data, currency, default_date):
    fx_date_raw = _get(data, FX_DATE_FIELDS)
    if fx_date_raw is None:
        if currency != "INR":
            raise ValueError("fx_date required for foreign currency")
        fx_date = default_date
    else:
        fx_date = _date(fx_date_raw, "fx_date")
    rate_raw = _get(data, FX_RATE_FIELDS)
    if rate_raw is None:
        if currency != "INR":
            raise ValueError("fx_rate required for foreign currency")
        rate = Decimal(1)
    else:
        rate = _rate(rate_raw)
        if currency == "INR":
            require(rate == Decimal(1), "INR fx_rate must be 1")
    return fx_date, rate


def _release(ctx, data, music):
    profile, campaign = _scope(ctx)
    raw = _get(data, ("release", "release_id", "release_identifier"))
    if music:
        require(profile == "music", "Music entries are limited to music")
        release = _text(raw, "release") if raw is not None else campaign
        require(release == campaign, "Release ID must equal campaign")
        return release
    if raw is not None:
        require(profile == "music", "Music entries are limited to music")
        release = _text(raw, "release")
        require(release == campaign, "Release ID must equal campaign")
        return release
    if profile == "music":
        return campaign
    return None


def _build_booking(ctx, data, key):
    _scope(ctx)
    artist_raw = _get(data, ("artist", "performer", "act"))
    artist = _text(artist_raw, "artist")
    require(ctx.profile == "music" and artist.casefold() in
            {item.casefold() for item in ctx.config.get("allowed_artists", [])},
            "Bookings require an artist on the configured music roster")
    agreement = _get(data, ("agreement", "agreed"))
    require(agreement is True, "Artist agreement required")
    promoter_raw = _get(data, ("promoter", "venue", "buyer"))
    require(promoter_raw is not None, "promoter required")
    promoter = _text(promoter_raw, "promoter")
    event_raw = _get(data, ("event_date", "show_date", "performance_date"))
    require(event_raw is not None, "event_date required")
    event_date = _date(event_raw, "event_date")
    required = {
        "fee": ("fee", "performance_fee", "fee_amount"),
        "travel_costs": ("travel_costs", "travel_cost", "travel", "expenses"),
        "deposit": ("deposit", "deposit_amount"),
        "balance": ("balance", "balance_amount"),
    }
    raw = {}
    for name, aliases in required.items():
        value = _get(data, aliases)
        require(value is not None, f"{name} required")
        raw[name] = value
    fee = _money(raw["fee"], "fee", positive=True)
    travel = _money(raw["travel_costs"], "travel_costs")
    deposit = _money(raw["deposit"], "deposit")
    balance = _money(raw["balance"], "balance")
    date_raw = _get(data, ("date", "entry_date", "recorded_date"))
    entry_date = _date(date_raw, "date") if date_raw is not None else event_date
    currency_raw = _get(data, ("currency", "ccy", "curr"))
    require(currency_raw is not None, "currency required")
    currency = _currency(currency_raw)
    fx_date, rate = _booking_conversion(data, currency, entry_date)
    fee_inr = (fee * rate).quantize(CENT, rounding=ROUND_HALF_UP)
    travel_inr = (travel * rate).quantize(CENT, rounding=ROUND_HALF_UP)
    deposit_inr = (deposit * rate).quantize(CENT, rounding=ROUND_HALF_UP)
    balance_inr = (balance * rate).quantize(CENT, rounding=ROUND_HALF_UP)
    net = fee - travel
    net_inr = fee_inr - travel_inr
    provided_net = _get(data, ("net_performance_income", "net_income"))
    if provided_net is not None:
        require(_signed_money(provided_net, "net_performance_income") == net,
                "net_performance_income must equal fee minus travel_costs")
    hours = _hours(data)
    status_raw = _get(data, ("status", "state"))
    status = "confirmed" if status_raw is None else _text(status_raw, "status").lower().replace(" ", "_")
    description = _optional_text(data, ("description", "note", "notes", "memo", "label"), "description")
    return {
        "entry_id": key,
        "kind": "booking",
        "date": entry_date,
        "entry_date": entry_date,
        "month": event_date[:7],
        "artist": artist,
        "agreement": True,
        "promoter": promoter,
        "event_date": event_date,
        "currency": currency,
        "fx_date": fx_date,
        "fx_rate": _plain(rate),
        "fee": _fmt_money(fee),
        "travel_costs": _fmt_money(travel),
        "deposit": _fmt_money(deposit),
        "balance": _fmt_money(balance),
        "net_performance_income": _fmt_money(net),
        "fee_inr": _fmt_money(fee_inr),
        "travel_costs_inr": _fmt_money(travel_inr),
        "deposit_inr": _fmt_money(deposit_inr),
        "balance_inr": _fmt_money(balance_inr),
        "net_performance_income_inr": _fmt_money(net_inr),
        "amount": None,
        "amount_inr": None,
        "hours": _fmt_qty(hours) if hours is not None else None,
        "status": status,
        "description": description,
        "release_id": None,
        "statement_ref": None,
        "payout_date": None,
        "deducted": False,
        "track_id": None,
        "store": None,
        "territory": None,
        "period": None,
    }


def _build_record(ctx, data, key):
    profile, _ = _scope(ctx)
    kind_raw = _get(data, ("kind", "type", "entry_type", "category"))
    require(kind_raw is not None, "kind required")
    kind = _kind(kind_raw)
    if kind == "booking":
        return _build_booking(ctx, data, key)
    today = _today(ctx)
    date_raw = _get(data, ("date", "entry_date", "recorded_date", "transaction_date",
                           "received_date", "paid_date", "incurred_date"))
    entry_date = _date(today.isoformat() if date_raw is None else date_raw, "date")
    month = entry_date[:7]
    description = _optional_text(data, ("description", "note", "notes", "memo", "label"), "description")
    source = _optional_text(data, ("source", "channel"), "source")
    statement_ref = _optional_text(data, STATEMENT_FIELDS, "statement_id")
    if kind == "hours":
        hours = _hours(data, required=True)
        return {
            "entry_id": key,
            "kind": "hours",
            "date": entry_date,
            "entry_date": entry_date,
            "month": month,
            "amount": None,
            "currency": None,
            "fx_date": None,
            "fx_rate": None,
            "amount_inr": None,
            "hours": _fmt_qty(hours),
            "description": description,
            "source": source,
            "release_id": None,
            "status": "logged",
            "statement_ref": statement_ref,
            "payout_date": None,
            "deducted": False,
            "track_id": None,
            "store": None,
            "territory": None,
            "period": None,
        }
    amount_raw = _get(data, ("amount", "amount_original", "value", "total"))
    require(amount_raw is not None, "amount required")
    amount = _money(amount_raw, "amount", positive=True)
    currency_raw = _get(data, ("currency", "ccy", "curr"))
    require(currency_raw is not None, "currency required")
    currency = _currency(currency_raw)
    fx_date, fx_rate, amount_inr = _conversion(data, currency, amount, entry_date)
    hours = _hours(data)
    release = _release(ctx, data, kind == "royalty")
    if kind == "royalty":
        require(profile == "music", "Music entries are limited to music")
    raw_status = _get(data, ("status", "state"))
    payout_raw = _get(data, PAYOUT_FIELDS)
    status = None
    payout_date = None
    deducted = False
    if kind == "royalty":
        if raw_status is None:
            status = "paid" if payout_raw not in (None, "") else "pending"
        else:
            text = _text(raw_status, "status").lower().replace(" ", "_")
            if text in ("pending", "unsettled", "expected", "accrued", "outstanding", "unpaid", "open"):
                status = "pending"
            elif text in ("paid", "settled", "received", "collected", "complete", "completed", "payout"):
                status = "paid"
            else:
                raise ValueError("invalid royalty status")
        if status == "paid":
            require(payout_raw not in (None, ""), "payout_date required for paid royalty")
            payout_date = _date(payout_raw, "payout_date")
            month = payout_date[:7]
        else:
            require(payout_raw in (None, ""), "pending royalty cannot have payout_date")
            month = entry_date[:7]
    elif kind == "fee":
        if raw_status is None:
            status = "agreed"
        else:
            text = _text(raw_status, "status").lower().replace(" ", "_")
            status = {"signed": "agreed", "active": "agreed", "won": "agreed",
                      "confirmed": "agreed"}.get(text, text)
    elif kind == "invoice":
        status = "issued" if raw_status is None else _text(raw_status, "status").lower().replace(" ", "_")
    elif kind == "receipt":
        if raw_status is None:
            status = "received"
        else:
            text = _text(raw_status, "status").lower().replace(" ", "_")
            if text in ("paid", "cleared", "settled", "collected", "received", "complete", "completed"):
                status = "received"
            elif text in ("pending", "expected", "due", "unpaid", "scheduled"):
                status = "pending"
            else:
                status = text
    else:  # cost
        if raw_status is None:
            status = "incurred"
        else:
            status = _text(raw_status, "status").lower().replace(" ", "_")
        deducted_raw = _get(data, ("deducted", "already_deducted", "is_deducted", "deducted_from_receipts"))
        if deducted_raw is None:
            deducted_raw = False
        require(type(deducted_raw) is bool, "invalid deducted")
        deducted = deducted_raw
    return {
        "entry_id": key,
        "kind": kind,
        "date": entry_date,
        "entry_date": entry_date,
        "month": month,
        "amount": _fmt_money(amount),
        "currency": currency,
        "fx_date": fx_date,
        "fx_rate": fx_rate,
        "amount_inr": _fmt_money(amount_inr),
        "hours": _fmt_qty(hours) if hours is not None else None,
        "description": description,
        "source": source,
        "release_id": release,
        "status": status,
        "statement_ref": statement_ref,
        "payout_date": payout_date,
        "deducted": deducted,
        "track_id": _optional_text(data, ("track", "track_id", "isrc", "track_isrc"), "track"),
        "store": _optional_text(data, ("store", "platform", "distributor"), "store"),
        "territory": _optional_text(data, ("territory", "territories"), "territory"),
        "period": _optional_text(data, ("period", "earning_period", "reporting_period"), "period"),
    }


def _output(record):
    out = dict(record)
    out["idempotency_key"] = record.get("entry_id")
    out["entry_date"] = record.get("date")
    return out


def _canonical(record):
    return json.dumps(record, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def _royalty_core_equal(first, second):
    keys = ("kind", "amount", "currency", "amount_inr", "release_id", "statement_ref")
    return all(first.get(key) == second.get(key) for key in keys)


def _row_record(row):
    return json.loads(row["record"])


def _save_entry(db, profile, campaign, entry_id, record, today, replace=False):
    now = today
    record = dict(record)
    record["entry_id"] = entry_id
    text = json.dumps(record, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    if replace:
        db.execute("""UPDATE finance_entries SET kind=?, month=?, entry_date=?, statement_ref=?,
            status=?, record=?, updated_at=? WHERE profile=? AND campaign=? AND entry_id=?""",
            (record["kind"], record["month"], record.get("date"), record.get("statement_ref"),
             record.get("status") or "", text, now, profile, campaign, entry_id))
    else:
        db.execute("""INSERT INTO finance_entries
            (profile, campaign, entry_id, kind, month, entry_date, statement_ref, status,
             record, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)""",
            (profile, campaign, entry_id, record["kind"], record["month"], record.get("date"),
             record.get("statement_ref"), record.get("status") or "", text, now, now))
    return record


def _entry(ctx, data):
    profile, campaign = _scope(ctx)
    db = ctx.db
    today = _today(ctx).isoformat()
    key_raw = _get(data, KEY_FIELDS)
    key = _text(key_raw, "idempotency_key", 200) if key_raw is not None else None
    existing = None
    if key is not None:
        row = db.execute("SELECT * FROM finance_entries WHERE profile=? AND campaign=? AND entry_id=?",
                         (profile, campaign, key)).fetchone()
        if row is not None:
            existing = _row_record(row)
    # Allow a pending royalty to be settled with only status/payout fields and the same key.
    if existing is not None and existing.get("kind") == "royalty" and not _has(
            data, ("amount", "amount_inr", "inr_amount", "value", "total", "currency", "ccy", "curr")):
        kind_raw = _get(data, ("kind", "type", "entry_type", "category"))
        if kind_raw is None or _kind(kind_raw) == "royalty":
            status_raw = _get(data, ("status", "state"))
            payout_raw = _get(data, PAYOUT_FIELDS)
            paid = False
            if status_raw is not None:
                text = _text(status_raw, "status").lower().replace(" ", "_")
                if text in ("paid", "settled", "received", "collected", "complete", "completed", "payout"):
                    paid = True
                elif text not in ("pending", "unsettled", "expected", "accrued", "outstanding", "unpaid", "open"):
                    raise ValueError("invalid royalty status")
            if payout_raw not in (None, ""):
                paid = True
            if paid:
                require(payout_raw not in (None, ""), "payout_date required for paid royalty")
                payout_date = _date(payout_raw, "payout_date")
                updated = dict(existing)
                updated["status"] = "paid"
                updated["payout_date"] = payout_date
                updated["month"] = payout_date[:7]
                saved = _save_entry(db, profile, campaign, key, updated, today, replace=True)
                return _output(saved)
            if existing.get("status") == "pending":
                return _output(existing)
            raise ValueError("Idempotency key conflict")
    record = _build_record(ctx, data, key or "")
    if key is None:
        key = hashlib.sha256(_canonical(record).encode("utf-8")).hexdigest()
        record["entry_id"] = key
        row = db.execute("SELECT * FROM finance_entries WHERE profile=? AND campaign=? AND entry_id=?",
                         (profile, campaign, key)).fetchone()
        if row is not None:
            existing = _row_record(row)
    if existing is not None:
        if _canonical(existing) == _canonical(record):
            return _output(existing)
        if (existing.get("kind") == "royalty" and record.get("kind") == "royalty"
                and _royalty_core_equal(existing, record)
                and existing.get("status") == "pending" and record.get("status") == "paid"):
            saved = _save_entry(db, profile, campaign, key, record, today, replace=True)
            return _output(saved)
        raise ValueError("Idempotency key conflict")
    # A paid or pending statement reference is one economic event, even if a caller retries with a new key.
    statement_ref = record.get("statement_ref")
    if statement_ref:
        if record.get("kind") == "royalty":
            rows = db.execute("""SELECT * FROM finance_entries WHERE profile=? AND campaign=?
                AND kind='royalty' AND statement_ref=?""", (profile, campaign, statement_ref)).fetchall()
            for row in rows:
                prior = _row_record(row)
                if not _royalty_core_equal(prior, record):
                    raise ValueError("Duplicate royalty statement")
                if prior.get("status") == "pending" and record.get("status") == "paid":
                    saved = _save_entry(db, profile, campaign, row["entry_id"], record, today, replace=True)
                    return _output(saved)
                return _output(prior)
        elif record.get("kind") == "receipt":
            rows = db.execute("""SELECT * FROM finance_entries WHERE profile=? AND campaign=?
                AND kind='royalty' AND statement_ref=?""", (profile, campaign, statement_ref)).fetchall()
            for row in rows:
                prior = _row_record(row)
                if prior.get("amount") != record.get("amount") or prior.get("currency") != record.get("currency"):
                    raise ValueError("Duplicate royalty statement")
                if prior.get("status") == "pending":
                    updated = dict(prior)
                    payout_date = record.get("payout_date") or record.get("date")
                    updated["status"] = "paid"
                    updated["payout_date"] = payout_date
                    updated["month"] = payout_date[:7]
                    saved = _save_entry(db, profile, campaign, row["entry_id"], updated, today, replace=True)
                    return _output(saved)
                return _output(prior)
    saved = _save_entry(db, profile, campaign, key, record, today, replace=False)
    return _output(saved)


def _month_end(month):
    year, number = int(month[:4]), int(month[5:7])
    if number == 12:
        end = date(year + 1, 1, 1)
    else:
        end = date(year, number + 1, 1)
    return date.fromordinal(end.toordinal() - 1).isoformat()


def _revenue(ctx, data):
    profile, campaign = _scope(ctx)
    db = ctx.db
    month = _month(_get(data, ("month", "period")))
    end = _month_end(month)
    target_row = db.execute(
        "SELECT * FROM finance_targets WHERE profile=? AND campaign=? AND month=?",
        (profile, campaign, month)).fetchone()
    target_out = _target_output(target_row) if target_row is not None else None
    entries = [_row_record(row) for row in db.execute(
        "SELECT * FROM finance_entries WHERE profile=? AND campaign=?", (profile, campaign)).fetchall()]

    fees = invoices = receipts = paid_royalties = ZERO
    costs_all = deducted_costs = pending_month = pending_outstanding = ZERO
    hours = ZERO
    booking_fee = booking_travel = booking_deposit = booking_balance = ZERO
    booking_net = ZERO
    booking_items = []
    month_entries = []
    counts = {}
    for record in entries:
        kind = record.get("kind")
        rec_month = record.get("month") or str(record.get("date", ""))[:7]
        if rec_month == month:
            month_entries.append(record)
            counts[kind] = counts.get(kind, 0) + 1
        if kind == "booking":
            if rec_month != month:
                continue
            if record.get("hours"):
                hours += Decimal(record["hours"])
            booking_fee += Decimal(record["fee_inr"])
            booking_travel += Decimal(record["travel_costs_inr"])
            booking_deposit += Decimal(record["deposit_inr"])
            booking_balance += Decimal(record["balance_inr"])
            booking_net += Decimal(record["net_performance_income_inr"])
            booking_items.append(_output(record))
            continue
        if kind == "royalty":
            if record.get("status") == "paid":
                if rec_month == month:
                    paid_royalties += Decimal(record["amount_inr"])
                    if record.get("hours"):
                        hours += Decimal(record["hours"])
            else:
                if rec_month == month:
                    pending_month += Decimal(record["amount_inr"])
                    if record.get("hours"):
                        hours += Decimal(record["hours"])
                if str(record.get("date", "9999-12-31")) <= end:
                    pending_outstanding += Decimal(record["amount_inr"])
            continue
        if rec_month != month:
            continue
        if record.get("hours"):
            hours += Decimal(record["hours"])
        value = Decimal(record["amount_inr"]) if record.get("amount_inr") is not None else ZERO
        status = record.get("status")
        if kind == "fee":
            if status not in ("cancelled", "canceled", "lost", "void", "draft", "proposed"):
                fees += value
        elif kind == "invoice":
            if status not in ("cancelled", "canceled", "void", "draft"):
                invoices += value
        elif kind == "receipt":
            if status == "received":
                receipts += value
        elif kind == "cost":
            if status not in ("cancelled", "canceled", "void"):
                costs_all += value
                if record.get("deducted"):
                    deducted_costs += value
        elif kind == "hours":
            pass
    revenue = receipts + paid_royalties
    subtracted_costs = costs_all - deducted_costs
    contribution = revenue - subtracted_costs
    contribution_per_hour = (contribution / hours) if hours > 0 else None
    if target_out is not None:
        target_inr = Decimal(target_out["target_inr"])
        max_spend = Decimal(target_out["max_spend_inr"])
        available_hours = Decimal(target_out["available_hours"])
        remaining_target = _fmt_money(target_inr - revenue)
        remaining_spend = _fmt_money(max_spend - costs_all)
        remaining_hours = _fmt_qty(available_hours - hours)
        target_inr_s = target_out["target_inr"]
        max_spend_s = target_out["max_spend_inr"]
        available_hours_s = target_out["available_hours"]
    else:
        remaining_target = remaining_spend = remaining_hours = None
        target_inr_s = max_spend_s = available_hours_s = None
    booking_summary = {
        "count": len(booking_items),
        "currency": "INR",
        "fee": _fmt_money(booking_fee),
        "fee_inr": _fmt_money(booking_fee),
        "travel_costs": _fmt_money(booking_travel),
        "travel_costs_inr": _fmt_money(booking_travel),
        "deposit": _fmt_money(booking_deposit),
        "deposit_inr": _fmt_money(booking_deposit),
        "balance": _fmt_money(booking_balance),
        "balance_inr": _fmt_money(booking_balance),
        "net_performance_income": _fmt_money(booking_net),
        "net_performance_income_inr": _fmt_money(booking_net),
        "items": booking_items,
    }
    cph = _fmt_money(contribution_per_hour) if contribution_per_hour is not None else None
    return {
        "profile": profile,
        "campaign": campaign,
        "month": month,
        "targets": target_out,
        "target_inr": target_inr_s,
        "revenue_target_inr": target_inr_s,
        "max_spend_inr": max_spend_s,
        "spend_cap_inr": max_spend_s,
        "available_hours": available_hours_s,
        "revenue": _fmt_money(revenue),
        "revenue_inr": _fmt_money(revenue),
        "net_receipts": _fmt_money(revenue),
        "cash_collected": _fmt_money(revenue),
        "cash_collected_inr": _fmt_money(revenue),
        "cash_receipts": _fmt_money(revenue),
        "receipts": _fmt_money(receipts),
        "receipts_inr": _fmt_money(receipts),
        "paid_royalties": _fmt_money(paid_royalties),
        "paid_royalties_inr": _fmt_money(paid_royalties),
        "fees": _fmt_money(fees),
        "fees_inr": _fmt_money(fees),
        "agreed_fees": _fmt_money(fees),
        "agreed_fees_inr": _fmt_money(fees),
        "invoices": _fmt_money(invoices),
        "invoices_inr": _fmt_money(invoices),
        "invoiced": _fmt_money(invoices),
        "invoiced_inr": _fmt_money(invoices),
        "spend_inr": _fmt_money(costs_all),
        "costs": _fmt_money(costs_all),
        "costs_inr": _fmt_money(costs_all),
        "direct_costs": _fmt_money(costs_all),
        "direct_costs_inr": _fmt_money(costs_all),
        "deducted_costs": _fmt_money(deducted_costs),
        "deducted_costs_inr": _fmt_money(deducted_costs),
        "costs_not_deducted": _fmt_money(subtracted_costs),
        "costs_not_deducted_inr": _fmt_money(subtracted_costs),
        "pending_royalties": _fmt_money(pending_outstanding),
        "pending_royalties_inr": _fmt_money(pending_outstanding),
        "pending_royalty_payout": _fmt_money(pending_outstanding),
        "pending_royalty_payout_inr": _fmt_money(pending_outstanding),
        "pending_royalties_in_month": _fmt_money(pending_month),
        "contribution": _fmt_money(contribution),
        "contribution_inr": _fmt_money(contribution),
        "hours": _fmt_qty(hours),
        "hours_logged": _fmt_qty(hours),
        "contribution_per_hour": cph,
        "contribution_per_hour_inr": cph,
        "remaining_target_inr": remaining_target,
        "remaining_spend_inr": remaining_spend,
        "remaining_hours": remaining_hours,
        "bookings": booking_summary,
        "net_performance_income": booking_summary["net_performance_income"],
        "net_performance_income_inr": booking_summary["net_performance_income_inr"],
        "counts": counts,
        "entries": [_output(record) for record in month_entries],
    }


def handle(ctx, action, data):
    if action not in ("targets", "entry", "revenue"):
        raise ValueError("Unknown finance action")
    if not isinstance(data, dict):
        raise ValueError("object required")
    setup(ctx.db)
    if action == "targets":
        return _targets(ctx, data)
    if action == "entry":
        return _entry(ctx, data)
    return _revenue(ctx, data)
