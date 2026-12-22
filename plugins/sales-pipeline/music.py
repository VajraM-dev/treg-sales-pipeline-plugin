"""Music label release marketing workflow.

The caller owns the transaction and the profile boundary. Never sends messages
or writes financial ledger entries.
"""
import hashlib
import json
import math
import priority
import re
import secrets
from datetime import date, timedelta
from urllib.parse import urlsplit

PROFILE = "music"
OUTLET_TYPES = {"dj", "radio", "premiere", "press", "curator", "community", "supporter"}
OUTLET_TYPE_ALIASES = {
    "dj": "dj",
    "djs": "dj",
    "dj/radio": "dj",
    "djs and radio hosts": "dj",
    "radio": "radio",
    "radio hosts": "radio",
    "premiere": "premiere",
    "premiere channel": "premiere",
    "premiere channels": "premiere",
    "press": "press",
    "music press": "press",
    "premiere channels and music press": "press",
    "curator": "curator",
    "curators": "curator",
    "playlist": "curator",
    "independent curator": "curator",
    "independent curators": "curator",
    "community": "community",
    "genre community": "community",
    "genre communities": "community",
    "supporter": "supporter",
    "supporters": "supporter",
    "existing supporter": "supporter",
    "existing supporters": "supporter",
}
CRITERIA = {
    "fit": 40,
    "activity": 20,
    "independence": 15,
    "audience": 15,
    "access": 10,
}
SCORE_ALIASES = {
    "musical_fit": "fit",
    "musical fit": "fit",
    "recent_activity": "activity",
    "recent activity": "activity",
    "relevant_activity": "activity",
    "support": "independence",
    "independent_support": "independence",
    "independent support": "independence",
    "support_independent_releases": "independence",
    "support for independent releases": "independence",
    "audience_relevance": "audience",
    "audience relevance": "audience",
    "submission_access": "access",
    "submission access": "access",
}
THRESHOLD = 70
REPLY_TASKS = {
    "interested": "Reply with next steps and one scoping question",
    "information": "Share the requested asset and agree a reconnect date",
    "wrong person": "Ask once for a referral and verify the right contact",
    "later": "Review requested reconnect",
    "out of office": "Review return manually",
    "no": None,
    "declined": None,
    "opt-out": None,
    "bounce": None,
}
REPLY_ALIASES = {
    "interested": "interested",
    "information": "information",
    "wrong person": "wrong person",
    "later": "later",
    "out of office": "out of office",
    "ooo": "out of office",
    "no": "no",
    "declined": "declined",
    "decline": "declined",
    "not interested": "declined",
    "opt out": "opt-out",
    "optout": "opt-out",
    "opt-out": "opt-out",
    "bounce": "bounce",
}
DEFAULT_ASKS = {
    "dj": "Let me know if it fits an upcoming set.",
    "radio": "Let me know if it fits an upcoming show.",
    "premiere": "Let me know if it fits your coverage.",
    "press": "Let me know if it fits your coverage.",
    "curator": "Consider this track for an upcoming playlist.",
    "community": "Have a listen and share if it fits.",
    "supporter": "Have a listen and let me know what you think.",
}
METRIC_FIELDS = ("visits", "store_clicks", "confirmed_purchases")
METRIC_ALIASES = {
    "visits": "visits",
    "traffic": "visits",
    "store_clicks": "store_clicks",
    "clicks": "store_clicks",
    "confirmed_purchases": "confirmed_purchases",
    "purchases": "confirmed_purchases",
}
FORBIDDEN_METRIC_KEYS = {
    "revenue",
    "income",
    "cost",
    "costs",
    "spend",
    "royalty",
    "royalties",
    "payout",
    "payouts",
    "profit",
    "sales_amount",
    "amount",
    "currency",
}
PITCH_ACTION_ALIASES = {
    "draft": "draft",
    "approve": "approve",
    "approved": "approve",
    "contacted": "contacted",
    "contact": "contacted",
    "manual-contact": "contacted",
    "manual_contact": "contacted",
    "reply": "reply",
    "followup": "followup",
    "follow-up": "followup",
    "follow_up": "followup",
    "opt-out": "opt-out",
    "opt_out": "opt-out",
    "optout": "opt-out",
}
PITCH_STEP_KEYS = ("step", "op", "operation", "event", "phase", "action")
LINK_PATTERN = re.compile(r"@|://|www\.|\b\w+\.[a-z]{2,}\b", re.I)
EXCLUSIVE_PATTERN = re.compile(r"\bexclusiv(?:e|ity|ely)\b", re.I)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def _dump(value):
    return json.dumps(value, allow_nan=False, ensure_ascii=False)


def _json_clone(value, key):
    try:
        return json.loads(_dump(value))
    except (TypeError, ValueError) as exc:
        raise ValueError(f"invalid {key}") from exc


def field(obj, key):
    require(isinstance(obj, dict), "object required")
    value = obj.get(key)
    require(isinstance(value, str) and value.strip() and value.isprintable(), f"invalid {key}")
    return value.strip()


def _text_value(value, key):
    require(isinstance(value, str) and value.strip() and value.isprintable(), f"invalid {key}")
    return value.strip()


def _optional_text(obj, key):
    require(isinstance(obj, dict), "object required")
    value = obj.get(key)
    if value is None:
        return None
    require(isinstance(value, str) and value.isprintable(), f"invalid {key}")
    value = value.strip()
    return value or None


def _optional_value_text(value, key):
    if value is None:
        return None
    require(isinstance(value, str) and value.isprintable(), f"invalid {key}")
    value = value.strip()
    return value or None


def _text_list(value, key, allow_empty=True):
    require(isinstance(value, list), f"invalid {key}")
    items = []
    for item in value:
        require(isinstance(item, str) and item.strip() and item.isprintable(), f"invalid {key}")
        items.append(item.strip())
    if not allow_empty:
        require(items, f"{key} required")
    return items


def _string_or_list(value, key):
    if isinstance(value, str):
        return [_text_value(value, key)]
    return _text_list(value, key, allow_empty=False)


def _safe_url_value(value, key, required=False):
    if value is None or value == "":
        if required:
            raise ValueError(f"invalid {key} URL")
        return None
    require(isinstance(value, str) and value.strip() and value.isprintable(), f"invalid {key} URL")
    value = value.strip()
    require(not any(ch.isspace() for ch in value) and "\\" not in value, f"invalid {key} URL")
    try:
        parsed = urlsplit(value)
        parsed.port
    except ValueError as exc:
        raise ValueError(f"invalid {key} URL") from exc
    require(parsed.scheme in {"http", "https"} and parsed.hostname
            and parsed.username is None and parsed.password is None
            and "@" not in parsed.netloc, f"invalid {key} URL")
    return value


def normalize_domain(value):
    require(isinstance(value, str), "domain required")
    domain = value.strip().lower().removeprefix("www.").removesuffix(".")
    require(len(domain) <= 253 and "." in domain and not domain.split(".")[-1].isdigit()
            and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part)
                    for part in domain.split(".")), "invalid domain")
    return domain


def normalize_email(value):
    require(isinstance(value, str) and value.strip() and value.isprintable(), "invalid email")
    email = value.strip().lower()
    local, sep, host = email.partition("@")
    require(sep == "@" and local and host
            and re.fullmatch(r"[a-z0-9_+%-]+(?:\.[a-z0-9_+%-]+)*", local)
            and re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?"
                             r"(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+", host),
            "invalid email")
    return email


def _parse_date_value(value, key):
    require(isinstance(value, str) and value.strip() and value.isprintable(), f"invalid {key}")
    value = value.strip()
    require(re.fullmatch(r"\d{4}-\d{2}-\d{2}", value), f"invalid {key}")
    try:
        day = date.fromisoformat(value)
    except ValueError as exc:
        raise ValueError(f"invalid {key}") from exc
    require(day.isoformat() == value, f"invalid {key}")
    return day


def _parse_date(obj, key):
    return _parse_date_value(obj.get(key), key)


def _domain(data):
    value = data.get("domain")
    if value is None or value == "":
        value = data.get("outlet_domain")
    require(isinstance(value, str) and value.strip(), "domain required")
    return normalize_domain(value)


def _optional_domain(data):
    value = data.get("domain")
    if value is None or value == "":
        value = data.get("outlet_domain")
    if value is None or value == "":
        return ""
    return normalize_domain(value)


def _allowed_artists(ctx):
    require(isinstance(ctx.config, dict), "config required")
    value = ctx.config.get("allowed_artists")
    if value is None:
        value = ctx.config.get("artists")
    require(isinstance(value, list) and value, "allowed_artists required")
    return _text_list(value, "allowed_artists", allow_empty=False)


def _assert_allowed_artist(ctx, artist):
    artists = _allowed_artists(ctx)
    require(artist.casefold() in {item.casefold() for item in artists}, "artist not allowlisted")


def _config_field(ctx, key):
    require(isinstance(ctx.config, dict), "config required")
    return field(ctx.config, key)


def _business_day(ctx, days):
    holidays = ctx.config.get("holidays", [])
    require(isinstance(holidays, list) and all(isinstance(day, str) for day in holidays),
            "invalid holidays")
    day = ctx.today
    while days:
        day += timedelta(days=1)
        if day.weekday() < 5 and day.isoformat() not in holidays:
            days -= 1
    return day.isoformat()


def _followup_delay(ctx):
    value = ctx.config.get("followup_business_days", 4)
    require(type(value) is int and 1 <= value <= 10, "invalid followup_business_days")
    return value


def _setup(ctx):
    db = ctx.db
    statements = (
        "CREATE TABLE IF NOT EXISTS releases ("
        "campaign TEXT PRIMARY KEY, release_id TEXT NOT NULL, record TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS outlets ("
        "domain TEXT PRIMARY KEY, record TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS pitches ("
        "domain TEXT PRIMARY KEY, record TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS channels ("
        "channel TEXT NOT NULL, domain TEXT NOT NULL, record TEXT NOT NULL, "
        "PRIMARY KEY (channel, domain))",
        "CREATE TABLE IF NOT EXISTS registry.outlets ("
        "domain TEXT PRIMARY KEY, "
        "name TEXT NOT NULL, "
        "outlet_type TEXT NOT NULL, "
        "status TEXT NOT NULL, "
        "score REAL NOT NULL, "
        "opted_out INTEGER NOT NULL DEFAULT 0, "
        "last_release TEXT NOT NULL, "
        "first_seen TEXT NOT NULL, "
        "last_contact TEXT, "
        "last_reply TEXT, "
        "updated TEXT NOT NULL, "
        "history TEXT NOT NULL)",
    )
    for statement in statements:
        db.execute(statement)


def _save_release(ctx, record):
    payload = _dump(record)
    ctx.db.execute(
        "INSERT INTO releases(campaign,release_id,record) VALUES (?,?,?) "
        "ON CONFLICT(campaign) DO UPDATE SET release_id=excluded.release_id, record=excluded.record",
        (ctx.campaign, record["release_id"], payload),
    )


def _load_release(ctx):
    row = ctx.db.execute(
        "SELECT release_id,record FROM releases WHERE campaign=?", (ctx.campaign,)
    ).fetchone()
    require(row is not None, "release brief not found")
    require(row["release_id"] == ctx.campaign, "release mismatch")
    try:
        record = json.loads(row["record"])
    except (TypeError, ValueError) as exc:
        raise ValueError("invalid release record") from exc
    require(isinstance(record, dict)
            and record.get("profile") == ctx.profile
            and record.get("campaign") == ctx.campaign
            and record.get("release_id") == ctx.campaign, "profile mismatch")
    return record


def _save_outlet(ctx, record):
    payload = _dump(record)
    ctx.db.execute(
        "INSERT INTO outlets(domain,record) VALUES (?,?) "
        "ON CONFLICT(domain) DO UPDATE SET record=excluded.record",
        (record["domain"], payload),
    )


def _load_outlet(ctx, domain):
    row = ctx.db.execute("SELECT record FROM outlets WHERE domain=?", (domain,)).fetchone()
    require(row is not None, "unknown outlet")
    try:
        record = json.loads(row["record"])
    except (TypeError, ValueError) as exc:
        raise ValueError("invalid outlet record") from exc
    require(isinstance(record, dict)
            and record.get("profile") == ctx.profile
            and record.get("campaign") == ctx.campaign
            and record.get("release_id") == ctx.campaign
            and record.get("domain") == domain, "profile mismatch")
    return record


def _get_pitch(ctx, domain):
    row = ctx.db.execute("SELECT record FROM pitches WHERE domain=?", (domain,)).fetchone()
    if row is None:
        return None
    try:
        record = json.loads(row["record"])
    except (TypeError, ValueError) as exc:
        raise ValueError("invalid pitch record") from exc
    require(isinstance(record, dict)
            and record.get("profile") == ctx.profile
            and record.get("campaign") == ctx.campaign
            and record.get("release_id") == ctx.campaign
            and record.get("domain") == domain, "profile mismatch")
    return record


def _load_pitch(ctx, domain):
    record = _get_pitch(ctx, domain)
    require(record is not None, "unknown pitch")
    return record


def _save_pitch(ctx, record):
    payload = _dump(record)
    ctx.db.execute(
        "INSERT INTO pitches(domain,record) VALUES (?,?) "
        "ON CONFLICT(domain) DO UPDATE SET record=excluded.record",
        (record["domain"], payload),
    )


def _get_registry(ctx, domain):
    row = ctx.db.execute(
        "SELECT domain,name,outlet_type,status,score,opted_out,last_release,first_seen,"
        "last_contact,last_reply,updated,history FROM registry.outlets WHERE domain=?",
        (domain,),
    ).fetchone()
    if row is None:
        return None
    try:
        history = json.loads(row["history"])
    except (TypeError, ValueError) as exc:
        raise ValueError("invalid registry history") from exc
    require(isinstance(history, list), "invalid registry history")
    return {
        "domain": row["domain"],
        "name": row["name"],
        "outlet_type": row["outlet_type"],
        "status": row["status"],
        "score": row["score"],
        "opted_out": bool(row["opted_out"]),
        "last_release": row["last_release"],
        "first_seen": row["first_seen"],
        "last_contact": row["last_contact"],
        "last_reply": row["last_reply"],
        "updated": row["updated"],
        "history": history,
    }


def _registry_write(ctx, domain, name, outlet_type, status, score, opted_out=0, *,
                    last_contact=None, last_reply=None, event=None, event_fields=None):
    existing = _get_registry(ctx, domain)
    today = ctx.today.isoformat()
    if existing is not None:
        history = list(existing["history"])
        first_seen = existing["first_seen"]
        if last_contact is None:
            last_contact = existing["last_contact"]
        if last_reply is None:
            last_reply = existing["last_reply"]
        opted_out = 1 if (opted_out or existing["opted_out"]) else 0
    else:
        history = []
        first_seen = today
        opted_out = 1 if opted_out else 0
    if event is not None:
        entry = {"release": ctx.campaign, "date": today, "event": event}
        if event_fields:
            entry.update(event_fields)
        if entry not in history:
            history.append(entry)
    if opted_out and status not in {"opted_out", "blocked"}:
        status = "opted_out"
    require(isinstance(status, str) and status.strip() and status.isprintable(),
            "invalid status")
    require(type(score) in (int, float) and math.isfinite(score), "invalid score")
    history_json = _dump(history)
    ctx.db.execute(
        "INSERT INTO registry.outlets(domain,name,outlet_type,status,score,opted_out,"
        "last_release,first_seen,last_contact,last_reply,updated,history) "
        "VALUES (?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(domain) DO UPDATE SET "
        "name=excluded.name,outlet_type=excluded.outlet_type,status=excluded.status,"
        "score=excluded.score,opted_out=excluded.opted_out,last_release=excluded.last_release,"
        "last_contact=excluded.last_contact,last_reply=excluded.last_reply,"
        "updated=excluded.updated,history=excluded.history",
        (domain, name, outlet_type, status, score, opted_out, ctx.campaign, first_seen,
         last_contact, last_reply, today, history_json),
    )


def _registry_from_pitch(ctx, outlet, pitch, event, *, status=None, opted_out=0,
                         last_reply=None, event_fields=None):
    _registry_write(
        ctx, outlet["domain"], outlet["name"], outlet["type"],
        status if status is not None else pitch.get("status", ""),
        outlet["score"], opted_out,
        last_contact=pitch.get("last_touch"),
        last_reply=last_reply,
        event=event, event_fields=event_fields,
    )


def _channel_key(value):
    require(isinstance(value, str) and value.strip() and value.isprintable(), "invalid channel")
    channel = value.strip().lower()
    require(re.fullmatch(r"[a-z0-9][a-z0-9 _.-]{0,62}", channel), "invalid channel")
    return channel


def _get_channel(ctx, channel, domain):
    row = ctx.db.execute(
        "SELECT record FROM channels WHERE channel=? AND domain=?", (channel, domain)
    ).fetchone()
    if row is None:
        return None
    try:
        record = json.loads(row["record"])
    except (TypeError, ValueError) as exc:
        raise ValueError("invalid channel record") from exc
    require(isinstance(record, dict)
            and record.get("profile") == ctx.profile
            and record.get("campaign") == ctx.campaign
            and record.get("release_id") == ctx.campaign
            and record.get("channel") == channel
            and record.get("domain") == domain, "profile mismatch")
    return record


def _save_channel(ctx, record):
    payload = _dump(record)
    ctx.db.execute(
        "INSERT INTO channels(channel,domain,record) VALUES (?,?,?) "
        "ON CONFLICT(channel,domain) DO UPDATE SET record=excluded.record",
        (record["channel"], record["domain"], payload),
    )


def _with_rates(record):
    result = dict(record)
    visits = result.get("visits", 0)
    result["click_rate"] = result.get("store_clicks", 0) / visits if visits else None
    result["purchase_rate"] = result.get("confirmed_purchases", 0) / visits if visits else None
    return result


def _metric_summary(records):
    visits = sum(item["visits"] for item in records)
    clicks = sum(item["store_clicks"] for item in records)
    purchases = sum(item["confirmed_purchases"] for item in records)
    return {
        "visits": visits,
        "store_clicks": clicks,
        "confirmed_purchases": purchases,
        "click_rate": clicks / visits if visits else None,
        "purchase_rate": purchases / visits if visits else None,
    }


def _normalise_outlet_type(value):
    text = _text_value(value, "type").lower()
    text = re.sub(r"\s+", " ", text)
    canonical = OUTLET_TYPE_ALIASES.get(text, text)
    require(canonical in OUTLET_TYPES, "invalid outlet type")
    return canonical


def _normalise_scores(scores, reasons):
    require(isinstance(scores, dict) and isinstance(reasons, dict),
            "scores and reasons required")
    normal_scores = {}
    for key, value in scores.items():
        require(isinstance(key, str), "invalid score criterion")
        canonical = SCORE_ALIASES.get(key.strip().lower(), key.strip().lower())
        require(canonical in CRITERIA, f"invalid score criterion: {key}")
        require(canonical not in normal_scores, "duplicate score criterion")
        normal_scores[canonical] = value
    normal_reasons = {}
    for key, value in reasons.items():
        require(isinstance(key, str), "invalid reason criterion")
        canonical = SCORE_ALIASES.get(key.strip().lower(), key.strip().lower())
        require(canonical in CRITERIA, f"invalid reason criterion: {key}")
        require(canonical not in normal_reasons, "duplicate reason criterion")
        require(isinstance(value, str) and value.strip() and value.isprintable(),
                f"invalid {canonical} reason")
        normal_reasons[canonical] = value.strip()
    require(set(normal_scores) == set(CRITERIA) and set(normal_reasons) == set(CRITERIA),
            "scores and reasons required")
    for key, weight in CRITERIA.items():
        value = normal_scores[key]
        require(type(value) in (int, float) and math.isfinite(value)
                and value in (0, weight / 2, weight), f"invalid {key} score")
    return normal_scores, normal_reasons


def _rights_confirmed(data):
    if data.get("rights_confirmed") is False or data.get("rights") is False \
            or data.get("rights_cleared") is False:
        return False
    if data.get("rights_confirmed") is True or data.get("rights") is True \
            or data.get("rights_cleared") is True or data.get("rights_clear") is True:
        return True
    rights = data.get("rights")
    if isinstance(rights, str):
        return rights.strip().lower() in {"confirmed", "cleared", "yes", "true"}
    return isinstance(rights, dict) and (
        rights.get("confirmed") is True or rights.get("cleared") is True
    )


def release_action(ctx, data):
    if not data:
        return _load_release(ctx)
    require(isinstance(data, dict), "object required")
    release_id = data.get("release_id", ctx.campaign)
    require(isinstance(release_id, str) and release_id.strip() and release_id.isprintable(),
            "invalid release_id")
    release_id = release_id.strip()
    require(release_id == ctx.campaign, "release_id must match campaign")
    artist = field(data, "artist")
    _assert_allowed_artist(ctx, artist)
    title = _optional_text(data, "title") or _optional_text(data, "release_title") or ""
    catalogue_number = (_optional_text(data, "catalogue_number")
                        or _optional_text(data, "catalogue") or "")
    release_date = _parse_date(data, "release_date")
    require(_rights_confirmed(data), "rights confirmation required")
    raw_tracks = data.get("tracks")
    if raw_tracks is None and "track" in data:
        raw_tracks = [data["track"]]
    require(isinstance(raw_tracks, list) and raw_tracks, "tracks required")
    tracks = []
    seen = set()
    for item in raw_tracks:
        if isinstance(item, str):
            track_title = _text_value(item, "track")
            track = {"title": track_title}
        elif isinstance(item, dict):
            track_title = field(item, "title")
            track = {"title": track_title}
            if item.get("isrc") not in (None, ""):
                track["isrc"] = field(item, "isrc")
        else:
            raise ValueError("invalid tracks")
        require(track_title.casefold() not in seen, "duplicate track")
        seen.add(track_title.casefold())
        tracks.append(track)

    def optional_list(keys, key):
        for name in keys:
            if name in data and data[name] not in (None, ""):
                return _string_or_list(data[name], key)
        return []

    territories = optional_list(("territories",), "territories")
    stores = optional_list(("stores", "available_stores"), "stores")
    shareable = optional_list(("shareable_assets", "public_assets"), "shareable_assets")
    royalty_reporting = data.get("royalty_reporting")
    if royalty_reporting not in (None, ""):
        require(royalty_reporting is True
                or (isinstance(royalty_reporting, str) and royalty_reporting.strip()
                    and royalty_reporting.isprintable()),
                "invalid royalty_reporting")
        if isinstance(royalty_reporting, str):
            royalty_reporting = royalty_reporting.strip()
    else:
        royalty_reporting = None

    private_link = None
    for key in ("private_promo_link", "private_link", "promo_link", "preview_link"):
        if key in data:
            private_link = _safe_url_value(data[key], key, required=False)
            break
    raw_purchase = None
    for key in ("purchase_links", "public_links", "store_links", "buy_links",
                "purchase_link"):
        if key in data:
            raw_purchase = data[key]
            break
    purchase_links = []
    if raw_purchase is not None:
        if isinstance(raw_purchase, str):
            raw_purchase = [raw_purchase]
        require(isinstance(raw_purchase, list), "invalid purchase_links")
        for link in raw_purchase:
            purchase_links.append(_safe_url_value(link, "purchase_links", required=True))
    released = release_date <= ctx.today
    if released:
        require(purchase_links, "released track needs public purchase links")

    today = ctx.today.isoformat()
    record = {
        "profile": ctx.profile,
        "campaign": ctx.campaign,
        "release_id": release_id,
        "artist": artist,
        "title": title,
        "catalogue_number": catalogue_number,
        "release_date": release_date.isoformat(),
        "released": released,
        "rights_confirmed": True,
        "territories": territories,
        "stores": stores,
        "royalty_reporting": royalty_reporting,
        "tracks": tracks,
        "private_promo_link": private_link,
        "purchase_links": purchase_links,
        "shareable_assets": shareable,
        "updated": today,
    }
    for key in ("upc", "genre", "artwork", "credits"):
        if data.get(key) not in (None, ""):
            record[key] = field(data, key)
    if data.get("bpm") not in (None, ""):
        bpm = data["bpm"]
        require(type(bpm) in (int, float) and math.isfinite(bpm) and bpm > 0,
                "invalid bpm")
        record["bpm"] = bpm
    for key in ("comparable_tracks", "listening_timestamps", "notes"):
        if key in data and data[key] is not None:
            record[key] = _json_clone(data[key], key)
    if data.get("focus_track") not in (None, ""):
        focus = field(data, "focus_track")
        require(any(track["title"].casefold() == focus.casefold() for track in tracks),
                "unknown focus track")
        record["focus_track"] = focus
    _save_release(ctx, record)
    return record


def outlet_action(ctx, data):
    require(isinstance(data, dict), "object required")
    domain = _domain(data)
    email = ""
    if data.get("email") not in (None, ""):
        email = normalize_email(data.get("email"))
    name = _optional_text(data, "name") or domain
    outlet_type = _normalise_outlet_type(data.get("type"))
    source_url = _safe_url_value(
        data.get("source_url") if data.get("source_url") is not None
        else data.get("evidence_url"), "source_url", required=True,
    )
    evidence_value = data.get("evidence_date")
    if evidence_value is None:
        evidence_value = data.get("signal_date")
    if evidence_value is None:
        evidence_value = data.get("date")
    evidence_date = _parse_date_value(evidence_value, "evidence_date")
    require(evidence_date <= ctx.today, "future evidence date")
    recent_activity = (_optional_text(data, "recent_activity")
                       or _optional_text(data, "evidence")
                       or _optional_text(data, "fact"))
    require(recent_activity, "invalid recent_activity")
    relevant_track = _optional_text(data, "relevant_track")
    reason_to_pitch = (_optional_text(data, "reason_to_pitch")
                       or _optional_text(data, "reason"))
    submission_route = _optional_text(data, "submission_route") or ""
    deadline = None
    if data.get("deadline") not in (None, ""):
        deadline = _parse_date(data, "deadline").isoformat()
    submission_open = data.get("submission_open", True)
    require(type(submission_open) is bool, "invalid submission_open")
    if data.get("closed") is not None:
        require(type(data.get("closed")) is bool, "invalid closed")
        if data.get("closed"):
            submission_open = False
    if data.get("submission_status") not in (None, ""):
        status_text = field(data, "submission_status").lower()
        require(status_text in {"open", "closed"}, "invalid submission_status")
        if status_text == "closed":
            submission_open = False
    rights_conflict_value = data.get("rights_conflict", False)
    rights_note = None
    if rights_conflict_value is None or rights_conflict_value == "":
        rights_conflict = False
    elif isinstance(rights_conflict_value, bool):
        rights_conflict = rights_conflict_value
    elif isinstance(rights_conflict_value, str) and rights_conflict_value.strip() \
            and rights_conflict_value.isprintable():
        rights_conflict = True
        rights_note = rights_conflict_value.strip()
    else:
        raise ValueError("invalid rights_conflict")
    followup_value = data.get("followup_allowed")
    if followup_value is None:
        followup_value = data.get("follow_up_allowed", False)
    require(type(followup_value) is bool, "invalid followup_allowed")
    followup_allowed = followup_value
    disqualifiers = []
    if "disqualifiers" in data:
        disqualifiers = _text_list(data.get("disqualifiers"), "disqualifiers")
    contact = _optional_text(data, "contact") or _optional_text(data, "contact_name")
    scores, reasons = _normalise_scores(data.get("scores"), data.get("reasons"))
    total = sum(scores.values())
    skip_reason = None
    if not submission_open:
        skip_reason = "closed submission"
    elif deadline and deadline < ctx.today.isoformat():
        skip_reason = "closed submission"
    elif rights_conflict:
        skip_reason = "rights conflict"
    elif disqualifiers:
        skip_reason = ", ".join(disqualifiers)
    elif total < 50:
        skip_reason = "Score below 50"
    if skip_reason:
        status, eligible = "skip", False
    elif total < THRESHOLD:
        status, eligible = "monitor", False
    else:
        status, eligible = "eligible", True
    existing_registry = _get_registry(ctx, domain)
    if existing_registry is not None and existing_registry["opted_out"]:
        raise ValueError("blocked")
    guard = ctx.check(domain, email)
    require(guard == "clear", guard)
    ctx.claim(domain, email)
    today = ctx.today.isoformat()
    record = {
        "profile": ctx.profile,
        "campaign": ctx.campaign,
        "release_id": ctx.campaign,
        "domain": domain,
        "name": name,
        "type": outlet_type,
        "contact": contact,
        "email": email or None,
        "source_url": source_url,
        "evidence_date": evidence_date.isoformat(),
        "recent_activity": recent_activity,
        "relevant_track": relevant_track,
        "reason_to_pitch": reason_to_pitch,
        "submission_route": submission_route,
        "deadline": deadline,
        "submission_open": submission_open,
        "rights_conflict": rights_conflict,
        "followup_allowed": followup_allowed,
        "disqualifiers": disqualifiers,
        "scores": scores,
        "reasons": reasons,
        "score": total,
        "status": status,
        "eligible": eligible,
        "skip_reason": skip_reason,
        "suppression": False,
        "updated": today,
    }
    if rights_note is not None:
        record["rights_conflict_note"] = rights_note
    _save_outlet(ctx, record)
    _registry_write(ctx, domain, name, outlet_type, status, total, 0,
                    event="outlet", event_fields={"status": status, "score": total})
    result = dict(record)
    result["relationship_history"] = _get_registry(ctx, domain)["history"]
    return result


def _pitch_link(release, today):
    release_day = date.fromisoformat(release["release_date"])
    if release_day <= today:
        links = release.get("purchase_links") or []
        require(links, "released track needs public purchase links")
        return links[0], True
    link = release.get("private_promo_link")
    require(link, "private promo link required")
    return link, False


def _require_pitch_context(ctx, domain, outlet, release):
    email = outlet.get("email") or ""
    guard = ctx.check(domain, email)
    require(guard == "clear", guard)
    registry = _get_registry(ctx, domain)
    require(not (registry and registry["opted_out"]), "blocked")
    require(not outlet.get("suppression"), "blocked")
    require(outlet.get("status") == "eligible" and outlet.get("eligible") is True,
            "outlet not eligible")
    require(outlet.get("score", 0) >= THRESHOLD, "outlet not eligible")
    require(outlet.get("submission_route"), "Confirm official submission route")
    require(not outlet.get("rights_conflict"), "rights conflict")
    require(outlet.get("submission_open") is not False, "closed submission")
    deadline = outlet.get("deadline")
    require(not deadline or deadline >= ctx.today.isoformat(), "closed submission")
    require(release.get("rights_confirmed") is True, "rights confirmation required")
    _assert_allowed_artist(ctx, release["artist"])


def _pitch_fingerprint(ctx, release, outlet, track_title, kind):
    sender = _config_field(ctx, "sender")
    signature = _config_field(ctx, "signature")
    link, released = _pitch_link(release, ctx.today)
    snapshot = {
        "sender": sender,
        "signature": signature,
        "release_id": release["release_id"],
        "artist": release["artist"],
        "release_date": release["release_date"],
        "rights_confirmed": bool(release["rights_confirmed"]),
        "track": track_title,
        "kind": kind,
        "link": link,
        "link_kind": "purchase" if released else "private_preview",
        "outlet_domain": outlet["domain"],
        "outlet_name": outlet["name"],
        "outlet_contact": outlet.get("contact") or "",
        "outlet_email": outlet.get("email") or "",
        "outlet_eligible": bool(outlet.get("eligible")),
        "outlet_status": outlet.get("status"),
        "outlet_deadline": outlet.get("deadline"),
        "outlet_open": outlet.get("submission_open"),
        "outlet_rights_conflict": outlet.get("rights_conflict"),
        "outlet_followup_allowed": outlet.get("followup_allowed"),
    }
    raw = _dump(snapshot).encode("utf-8")
    return hashlib.sha256(raw).hexdigest()


def _validate_draft_text(value, key):
    text = _optional_value_text(value, key)
    require(text is not None, f"{key} required")
    require(not LINK_PATTERN.search(text), "use configured links only")
    require(not EXCLUSIVE_PATTERN.search(text), "do not promise exclusivity")
    return text


def _pitch_draft(ctx, data, followup):
    domain = _domain(data)
    outlet = _load_outlet(ctx, domain)
    release = _load_release(ctx)
    _require_pitch_context(ctx, domain, outlet, release)
    existing = _get_pitch(ctx, domain)
    if followup:
        require(existing is not None, "no pitch to follow up")
        status = existing.get("status")
        active_followup_draft = (status in {"drafted", "ready"}
                                 and (existing.get("draft") or {}).get("kind") == "followup")
        require(status == "contacted" or active_followup_draft,
                "no active contact to follow up")
        require(not existing.get("suppression"), "blocked")
        require(existing.get("touches") == 1 and existing.get("followup_count", 0) == 0,
                "one follow-up allowed only")
        require(existing.get("delivered") is True, "delivery required for follow-up")
        require(outlet.get("followup_allowed") is True, "follow-up not allowed")
        due = existing.get("next_date")
        require(due and ctx.today.isoformat() >= due, "follow-up not due")
        previous_draft = existing.get("draft") or {}
        default_observation = "Following up once as a brief reminder."
        default_ask = previous_draft.get("ask") or DEFAULT_ASKS[outlet["type"]]
        track_value = data.get("track", data.get("track_title"))
        if track_value in (None, ""):
            track_title = previous_draft.get("track")
        else:
            track_title = _text_value(track_value, "track")
        require(track_title, "track required")
    else:
        if existing is not None:
            require(existing.get("touches", 0) == 0, "contact already recorded")
            require(existing.get("status") not in {"replied", "closed", "blocked"},
                    "sequence closed")
        default_observation = outlet.get("recent_activity")
        default_ask = DEFAULT_ASKS[outlet["type"]]
        track_title = _text_value(data.get("track", data.get("track_title")), "track")
    track = next((item for item in release["tracks"]
                  if item["title"].casefold() == track_title.casefold()), None)
    require(track is not None, "unknown track")
    track_title = track["title"]
    observation_value = data.get("observation")
    if observation_value in (None, ""):
        observation_value = data.get("note")
    if observation_value in (None, ""):
        observation_value = data.get("message")
    observation = _validate_draft_text(
        _optional_value_text(observation_value, "observation") or default_observation,
        "observation",
    )
    ask_value = data.get("ask")
    if ask_value in (None, ""):
        ask_value = data.get("next_step")
    ask = _validate_draft_text(
        _optional_value_text(ask_value, "ask") or default_ask,
        "ask",
    )
    sender = _config_field(ctx, "sender")
    signature = _config_field(ctx, "signature")
    link, released = _pitch_link(release, ctx.today)
    greeting = outlet.get("contact") or outlet.get("name")
    if released:
        detail = f"{observation} {track_title} by {release['artist']}. Live link: {link}"
    else:
        detail = f"{observation} {track_title} by {release['artist']}. Private preview: {link}"
    body = f"Hey {greeting},\n\n{detail}\n\n{ask}\n\n{signature}"
    draft = {
        "kind": "followup" if followup else "pitch",
        "sender": sender,
        "recipient": outlet.get("email") or None,
        "outlet": domain,
        "track": track_title,
        "track_isrc": track.get("isrc"),
        "link": link,
        "link_kind": "purchase" if released else "private_preview",
        "subject": f"Music label — {release['artist']} — {track_title}",
        "body": body,
        "observation": observation,
        "ask": ask,
        "created": ctx.today.isoformat(),
    }
    draft_id = secrets.token_hex(16)
    fingerprint = _pitch_fingerprint(ctx, release, outlet, track_title, draft["kind"])
    if followup:
        pitch = existing
        pitch["history"] = list(pitch.get("history") or [])
        pitch["history"].append({"event": "followup_draft", "date": ctx.today.isoformat()})
        pitch.update(
            draft=draft,
            draft_id=draft_id,
            approved=False,
            status="drafted",
            fingerprint=fingerprint,
            next_action="Review draft and release checks",
            next_date=ctx.today.isoformat(),
        )
    else:
        pitch = {
            "profile": ctx.profile,
            "campaign": ctx.campaign,
            "release_id": ctx.campaign,
            "domain": domain,
            "draft": draft,
            "draft_id": draft_id,
            "approved": False,
            "status": "drafted",
            "fingerprint": fingerprint,
            "touches": 0,
            "followup_count": 0,
            "first_contact": None,
            "last_touch": None,
            "delivered": None,
            "next_action": "Review draft and release checks",
            "next_date": ctx.today.isoformat(),
            "reply": None,
            "suppression": False,
            "answered": False,
            "history": [{"event": "draft", "date": ctx.today.isoformat(), "kind": "pitch"}],
        }
    _save_pitch(ctx, pitch)
    _registry_from_pitch(ctx, outlet, pitch, "draft", status="drafted",
                         event_fields={"kind": draft["kind"]})
    return pitch


def _pitch_approve(ctx, data):
    domain = _domain(data)
    outlet = _load_outlet(ctx, domain)
    pitch = _load_pitch(ctx, domain)
    release = _load_release(ctx)
    require(pitch.get("status") == "drafted" and pitch.get("draft"), "review draft first")
    require(data.get("reviewed") is True or data.get("approved") is True
            or data.get("human_approved") is True,
            "explicit human review required")
    draft_id = data.get("draft_id")
    require(isinstance(draft_id, str) and draft_id.strip()
            and draft_id.strip() == pitch.get("draft_id"),
            "Review the latest draft first")
    _require_pitch_context(ctx, domain, outlet, release)
    fingerprint = _pitch_fingerprint(
        ctx, release, outlet, pitch["draft"]["track"], pitch["draft"]["kind"]
    )
    require(fingerprint == pitch.get("fingerprint"), "configuration changed, redraft")
    pitch["status"] = "ready"
    pitch["approved"] = True
    pitch["approved_date"] = ctx.today.isoformat()
    pitch["next_action"] = "Manual outreach only"
    pitch["next_date"] = ctx.today.isoformat()
    pitch["history"] = list(pitch.get("history") or [])
    pitch["history"].append({"event": "approve", "date": ctx.today.isoformat()})
    _save_pitch(ctx, pitch)
    _registry_from_pitch(ctx, outlet, pitch, "approved", status="ready")
    return pitch


def _pitch_contacted(ctx, data):
    domain = _domain(data)
    outlet = _load_outlet(ctx, domain)
    pitch = _load_pitch(ctx, domain)
    release = _load_release(ctx)
    require(pitch.get("status") == "ready" and pitch.get("approved") is True,
            "approve draft first")
    draft_id = data.get("draft_id")
    require(isinstance(draft_id, str) and draft_id.strip()
            and draft_id.strip() == pitch.get("draft_id"),
            "Review the latest draft first")
    require(type(data.get("delivered")) is bool, "approved delivery record required")
    _require_pitch_context(ctx, domain, outlet, release)
    fingerprint = _pitch_fingerprint(
        ctx, release, outlet, pitch["draft"]["track"], pitch["draft"]["kind"]
    )
    require(fingerprint == pitch.get("fingerprint"), "configuration changed, redraft")
    draft = pitch["draft"]
    kind = draft.get("kind")
    require(kind in {"pitch", "followup"}, "invalid draft")
    today = ctx.today.isoformat()
    delivered = data.get("delivered")
    if kind == "followup":
        require(pitch.get("touches") == 1 and pitch.get("followup_count", 0) == 0,
                "one follow-up allowed only")
        pitch["followup_count"] = 1
    else:
        require(pitch.get("touches", 0) == 0, "pitch already contacted")
        pitch["first_contact"] = today
    pitch["touches"] = pitch.get("touches", 0) + 1
    pitch["delivered"] = delivered
    pitch["last_touch"] = today
    pitch["approved"] = False
    pitch["status"] = "contacted"
    if kind == "followup":
        pitch["next_action"] = None
        pitch["next_date"] = None
    elif delivered and outlet.get("followup_allowed") is True:
        pitch["next_action"] = "Review follow-up"
        pitch["next_date"] = _business_day(ctx, _followup_delay(ctx))
    else:
        pitch["next_action"] = None
        pitch["next_date"] = None
    pitch["history"] = list(pitch.get("history") or [])
    pitch["history"].append({
        "event": "followup" if kind == "followup" else "contacted",
        "date": today,
        "delivered": delivered,
    })
    _save_pitch(ctx, pitch)
    _registry_from_pitch(
        ctx, outlet, pitch,
        "followup" if kind == "followup" else "contacted",
        status="contacted",
        event_fields={"delivered": delivered},
    )
    return pitch


def _normalise_reply_kind(data):
    value = data.get("kind")
    if value is None:
        value = data.get("reply")
    if value is None:
        value = data.get("outcome")
    text = _text_value(value, "reply")
    text = re.sub(r"\s+", " ", text.lower().replace("-", " ").replace("_", " "))
    canonical = REPLY_ALIASES.get(text)
    require(canonical is not None, "unknown reply")
    return canonical


def _pitch_reply(ctx, data):
    domain = _domain(data)
    outlet = _load_outlet(ctx, domain)
    pitch = _load_pitch(ctx, domain)
    kind = _normalise_reply_kind(data)
    today = ctx.today.isoformat()
    stop = kind in {"opt-out", "bounce"}
    email = outlet.get("email") or ""
    if data.get("email") not in (None, ""):
        email = normalize_email(data.get("email"))
    if not stop:
        guard = ctx.check(domain, email)
        require(guard == "clear", guard)
        registry = _get_registry(ctx, domain)
        require(not (registry and registry["opted_out"]), "blocked")
        require(not pitch.get("suppression"), "blocked")
        require(pitch.get("touches", 0) > 0
                and pitch.get("status") in {"contacted", "ready", "drafted", "replied"},
                "no active conversation")
    task = REPLY_TASKS[kind]
    if kind in {"later", "out of office"}:
        due_day = _parse_date(data, "date")
        require(due_day >= ctx.today, "past return date")
        due = due_day.isoformat()
    else:
        due = _business_day(ctx, 1) if task else None
    if kind in {"opt-out", "bounce"}:
        ctx.suppress(domain, email)
        pitch["suppression"] = True
        pitch["status"] = "closed"
        pitch["next_action"] = None
        pitch["next_date"] = None
        outlet["status"] = "blocked"
        outlet["eligible"] = False
        outlet["suppression"] = True
        outlet["updated"] = today
        _save_outlet(ctx, outlet)
    elif kind in {"no", "declined"}:
        pitch["status"] = "closed"
        pitch["next_action"] = None
        pitch["next_date"] = None
    else:
        pitch["status"] = "replied"
        pitch["next_action"] = task
        pitch["next_date"] = due
    pitch["approved"] = False
    pitch["reply"] = kind
    pitch["answered"] = False
    pitch["last_touch"] = today
    if "objection" in data and data.get("objection") not in (None, ""):
        pitch["objection"] = _text_value(data.get("objection"), "objection")
    pitch["history"] = list(pitch.get("history") or [])
    pitch["history"].append({"event": kind, "date": today})
    _save_pitch(ctx, pitch)
    if kind in {"opt-out", "bounce"}:
        _registry_from_pitch(
            ctx, outlet, pitch, kind,
            status="opted_out" if kind == "opt-out" else "blocked",
            opted_out=1 if kind == "opt-out" else 0,
            last_reply=kind,
        )
    else:
        _registry_from_pitch(
            ctx, outlet, pitch, "reply",
            status=pitch["status"],
            last_reply=kind,
            event_fields={"outcome": kind},
        )
    return pitch


def _pitch_opt_out(ctx, data):
    domain = _domain(data)
    outlet = _load_outlet(ctx, domain)
    email = outlet.get("email") or ""
    if data.get("email") not in (None, ""):
        email = normalize_email(data.get("email"))
    ctx.suppress(domain, email)
    today = ctx.today.isoformat()
    pitch = _get_pitch(ctx, domain)
    if pitch is None:
        pitch = {
            "profile": ctx.profile,
            "campaign": ctx.campaign,
            "release_id": ctx.campaign,
            "domain": domain,
            "draft": None,
            "draft_id": None,
            "approved": False,
            "status": "closed",
            "fingerprint": None,
            "touches": 0,
            "followup_count": 0,
            "first_contact": None,
            "last_touch": today,
            "delivered": None,
            "next_action": None,
            "next_date": None,
            "reply": "opt-out",
            "suppression": True,
            "answered": False,
            "history": [],
        }
    else:
        pitch["approved"] = False
        pitch["status"] = "closed"
        pitch["reply"] = "opt-out"
        pitch["suppression"] = True
        pitch["next_action"] = None
        pitch["next_date"] = None
        pitch["last_touch"] = today
        pitch["history"] = list(pitch.get("history") or [])
    pitch["history"].append({"event": "opt-out", "date": today})
    outlet["status"] = "blocked"
    outlet["eligible"] = False
    outlet["suppression"] = True
    outlet["updated"] = today
    _save_outlet(ctx, outlet)
    _save_pitch(ctx, pitch)
    _registry_from_pitch(ctx, outlet, pitch, "opt-out", status="opted_out",
                         opted_out=1, last_reply="opt-out")
    return pitch


def _pitch_step(data):
    for key in PITCH_STEP_KEYS:
        if key in data and data[key] not in (None, ""):
            value = data[key]
            require(isinstance(value, str) and value.strip() and value.isprintable(),
                    "invalid pitch step")
            alias = PITCH_ACTION_ALIASES.get(value.strip().lower())
            if alias is None and key == "action":
                continue
            require(alias is not None, "unknown pitch step")
            return alias
    if "kind" in data:
        value = data.get("kind")
        if isinstance(value, str):
            alias = PITCH_ACTION_ALIASES.get(value.strip().lower())
            if alias is not None:
                return alias
    raise ValueError("pitch step required")


def pitch_action(ctx, data):
    require(isinstance(data, dict), "object required")
    step = _pitch_step(data)
    if step == "draft":
        followup = data.get("followup", False)
        require(type(followup) is bool, "invalid followup")
        return _pitch_draft(ctx, data, followup)
    if step == "followup":
        return _pitch_draft(ctx, data, True)
    if step == "approve":
        return _pitch_approve(ctx, data)
    if step == "contacted":
        return _pitch_contacted(ctx, data)
    if step == "reply":
        return _pitch_reply(ctx, data)
    if step == "opt-out":
        return _pitch_opt_out(ctx, data)
    raise ValueError("unknown pitch step")


def channel_action(ctx, data):
    require(isinstance(data, dict), "object required")
    _load_release(ctx)
    nested = data.get("metrics")
    if nested is not None:
        require(isinstance(nested, dict), "invalid metrics")
        source = nested
        write = True
    else:
        source = data
        write = any(key in data for key in METRIC_ALIASES)
    for collection in (data, source):
        for key in collection:
            if isinstance(key, str) and key.strip().lower() in FORBIDDEN_METRIC_KEYS:
                raise ValueError("financial ledger not supported")
    provided = {}
    if write:
        for key, value in source.items():
            if isinstance(key, str) and key in METRIC_ALIASES:
                canonical = METRIC_ALIASES[key]
                require(canonical not in provided, "duplicate metric")
                require(type(value) is int and value >= 0, f"invalid {canonical}")
                provided[canonical] = value
        require(provided, "metric values required")
        channel = _channel_key(data.get("channel"))
        domain = _optional_domain(data)
        existing = _get_channel(ctx, channel, domain)
        counts = {
            key: (existing.get(key, 0) if existing is not None else 0)
            for key in METRIC_FIELDS
        }
        counts.update(provided)
        link_value = data.get("link")
        if link_value is None:
            link_value = data.get("tagged_link")
        if link_value is None:
            link_value = data.get("landing_link")
        if link_value is None:
            link_value = data.get("tagged_url")
        if link_value is None:
            link_value = data.get("url")
        link = _safe_url_value(link_value, "link", required=False)
        if link is None and existing is not None:
            link = existing.get("link")
        record = {
            "profile": ctx.profile,
            "campaign": ctx.campaign,
            "release_id": ctx.campaign,
            "channel": channel,
            "domain": domain,
            "link": link,
            **counts,
            "updated": ctx.today.isoformat(),
        }
        _save_channel(ctx, record)
        return _with_rates(record)

    channel_filter = None
    if data.get("channel") not in (None, ""):
        channel_filter = _channel_key(data.get("channel"))
    domain_filter = None
    if data.get("domain") not in (None, "") or data.get("outlet_domain") not in (None, ""):
        domain_filter = _optional_domain(data)
    rows = ctx.db.execute(
        "SELECT channel,domain,record FROM channels ORDER BY channel,domain"
    ).fetchall()
    records = []
    for row in rows:
        try:
            record = json.loads(row["record"])
        except (TypeError, ValueError) as exc:
            raise ValueError("invalid channel record") from exc
        require(isinstance(record, dict)
                and record.get("profile") == ctx.profile
                and record.get("campaign") == ctx.campaign
                and record.get("release_id") == ctx.campaign
                and record.get("channel") == row["channel"]
                and record.get("domain") == row["domain"], "profile mismatch")
        if channel_filter is not None and record["channel"] != channel_filter:
            continue
        if domain_filter is not None and record["domain"] != domain_filter:
            continue
        records.append(_with_rates(record))
    if channel_filter is not None or domain_filter is not None:
        summary = _metric_summary(records)
        return {
            "release_id": ctx.campaign,
            "channel": channel_filter,
            "domain": domain_filter or None,
            **summary,
            "records": records,
        }
    grouped = {}
    for record in records:
        grouped.setdefault(record["channel"], []).append(record)
    channels = []
    for channel in sorted(grouped):
        summary = _metric_summary(grouped[channel])
        channels.append({"channel": channel, **summary, "outlets": len(grouped[channel])})
    return {
        "release_id": ctx.campaign,
        "channels": channels,
        "totals": _metric_summary(records),
    }


def queue(ctx, data):
    _setup(ctx)
    if data:
        domain = _domain(data)
        outlet = _load_outlet(ctx,domain)
        pitch = _get_pitch(ctx,domain)
        guard = ctx.check(domain,outlet.get("email") or "")
        outlet.update(priority.music(ctx.today,outlet,guard,(pitch or {}).get("status",outlet["status"])))
        return dict(outlet=outlet,pitch=pitch,relationship=_get_registry(ctx,domain),guard=guard)
    items = []
    for row in ctx.db.execute("SELECT domain FROM outlets ORDER BY domain"):
        domain = row["domain"]
        outlet = _load_outlet(ctx,domain)
        pitch = _get_pitch(ctx,domain) or {}
        items.append(dict(domain=domain,score=outlet["score"],source_url=outlet["source_url"],
                          status=pitch.get("status",outlet["status"]),deadline=outlet.get("deadline"),
                          guard=ctx.check(domain,outlet.get("email") or ""),
                          next_action=pitch.get("next_action"),next_date=pitch.get("next_date")))
        items[-1].update(priority.music(ctx.today,outlet,items[-1]["guard"],items[-1]["status"]))
    return sorted(items,key=priority.rank)


def handle(ctx, action, data):
    require(getattr(ctx, "profile", None) == PROFILE, "music profile required")
    require(isinstance(getattr(ctx, "campaign", None), str)
            and ctx.campaign.strip() and ctx.campaign.isprintable(), "invalid campaign")
    require(isinstance(data, dict), "object required")
    require(isinstance(action, str), "action required")
    require(ctx.db is not None, "database required")
    action = action.strip().lower()
    if action in PITCH_ACTION_ALIASES:
        data = dict(data)
        data.setdefault("step", action)
        action = "pitch"
    require(action in {"release", "outlet", "pitch", "channel"}, "unknown action")
    _setup(ctx)
    if action == "release":
        return release_action(ctx, data)
    if action == "outlet":
        return outlet_action(ctx, data)
    if action == "pitch":
        return pitch_action(ctx, data)
    return channel_action(ctx, data)
