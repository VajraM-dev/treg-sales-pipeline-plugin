"""Local CRM transitions. The caller owns the transaction and the profile boundary."""
import json
import math
import re
import secrets
import priority
from datetime import date, timedelta
from urllib.parse import urlsplit

WEIGHTS = {"fit": 30, "activity": 25, "problem": 20, "offer": 15, "role": 10}
REPLIES = {
    "interested": "Offer two meeting options and one scoping question",
    "information": "Share requested asset and agree a reconnect date",
    "wrong person": "Ask once for referral and verify ownership",
    "later": "Review requested reconnect",
    "out of office": "Review return manually",
    "no": None, "opt-out": None, "bounce": None,
}
STAGES = {
    "discovery held": {"replied", "contacted", "later"},
    "opportunity": {"discovery held"},
    "proposal": {"opportunity"},
    "won": {"proposal"},
    "lost": {"replied", "discovery held", "opportunity", "proposal", "later"},
    "later": {"replied", "discovery held", "opportunity", "proposal"},
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def field(obj, key):
    value = obj.get(key)
    require(isinstance(value, str) and value.strip() and value.isprintable(), f"invalid {key}")
    return value.strip()


def normalize_domain(value):
    require(isinstance(value, str), "domain required")
    domain = value.strip().lower().removeprefix("www.").removesuffix(".")
    require(len(domain) <= 253 and "." in domain and not domain.split(".")[-1].isdigit()
            and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part)
                    for part in domain.split(".")), "invalid domain")
    return domain


def url(obj, key):
    value = field(obj, key)
    parsed = urlsplit(value)
    require(parsed.scheme in {"http", "https"} and parsed.hostname and not parsed.username
            and " " not in value and "\\" not in value, f"invalid {key} URL")
    return value


def business_day(ctx, days):
    day = ctx.today
    while days:
        day += timedelta(days=1)
        if day.weekday() < 5 and day.isoformat() not in ctx.config.get("holidays", []):
            days -= 1
    return day.isoformat()


def account(ctx, domain):
    row = ctx.db.execute("SELECT campaign,record FROM accounts WHERE domain=?", (domain,)).fetchone()
    require(row, "unknown account")
    require(row[0] == ctx.campaign, "review required")
    record = json.loads(row[1])
    require(record["profile"] == ctx.profile and record["campaign"] == ctx.campaign
            and record["domain"] == domain, "profile mismatch")
    return record


def save(ctx, rec, event, **details):
    rec["history"].append(dict(event=event, date=ctx.today.isoformat(), **details))
    ctx.db.execute("INSERT INTO accounts VALUES (?,?,?) ON CONFLICT(domain) DO UPDATE SET record=excluded.record",
                   (rec["domain"], ctx.campaign, json.dumps(rec, allow_nan=False)))
    return rec


def check(ctx, domain, email=""):
    result = ctx.check(domain, email)
    require(result == "clear", result)


def research(ctx, row):
    require(isinstance(row, dict), "invalid research row")
    domain = normalize_domain(row.get("domain"))
    check(ctx, domain)
    day = date.fromisoformat(field(row, "signal_date"))
    require(day <= ctx.today, "future signal")
    scores, reasons = row.get("scores"), row.get("reasons")
    require(isinstance(scores, dict) and isinstance(reasons, dict)
            and scores.keys() == reasons.keys() == WEIGHTS.keys(), "scores and reasons required")
    for key, weight in WEIGHTS.items():
        field(reasons, key)
        require(type(scores[key]) in (int, float) and scores[key] in (0, weight/2, weight),
                f"invalid {key} score")
    exclusions = row.get("disqualifiers", [])
    require(isinstance(exclusions, list) and all(isinstance(e, str) and e.strip() for e in exclusions),
            "invalid disqualifiers")
    evidence = {k: field(row, k) for k in ("signal_type", "fact", "hypothesis")}
    evidence.update(source_url=url(row, "source_url"), signal_date=day.isoformat(),
                    scores=scores, reasons=reasons, score=sum(scores.values()), disqualifiers=exclusions)
    if ctx.db.execute("SELECT 1 FROM accounts WHERE domain=?", (domain,)).fetchone():
        rec = account(ctx, domain)
        if rec["signal_date"] >= day.isoformat():
            return rec
        if rec["status"] in {"qualified", "verified", "drafted", "ready"} and not rec["touches"]:
            rec.update(approved=False)
            for key in ("draft","draft_id","verification","verified_date","email","contact","role","review"):
                rec.pop(key, None)
        elif rec["status"] not in {"researched", "monitor", "archived"}:
            # New evidence must not overwrite the basis of an approved draft or reopen a sequence.
            if not any(h.get("signal_date") == day.isoformat() for h in rec["history"]):
                if rec["status"] in {"contacted", "drafted", "ready"} and (exclusions or evidence["score"] < 70):
                    rec.update(approved=False, status="review required", next_action="Review changed fit",
                               next_date=ctx.today.isoformat())
                return save(ctx, rec, "signal", **evidence)
            return rec
    else:
        rec = dict(domain=domain, campaign=ctx.campaign, profile=ctx.profile, owner=field(ctx.config, "owner"),
                   history=[], touches=0, suppression=False, approved=False, expected_value=0)
    ctx.claim(domain)
    rec.pop("archive_reason", None)
    score = evidence["score"]
    if exclusions or score < 50:
        status, task = "archived", None
        rec["archive_reason"] = ", ".join(exclusions) or "Score below 50"
    elif score < 70:
        status, task = "monitor", "Monitor for " + ", ".join(k for k in WEIGHTS if scores[k] < WEIGHTS[k])
    else:
        status, task = "researched", "Review evidence, ownership and fit"
    rec.update(**evidence, status=status, next_action=task, next_date=ctx.today.isoformat() if task else None)
    return save(ctx, rec, "research", **evidence)


def draft(ctx, rec, data):
    cfg = ctx.config
    proof = field(data, "proof")
    require(isinstance(cfg.get("proof"), list) and proof in cfg["proof"]
            and isinstance(cfg.get("proof_sources"), dict), "unapproved proof")
    source = url(cfg["proof_sources"], proof)
    require(field(cfg, "owner") == rec["owner"], "owner mismatch")
    sender, signature, calendar = field(cfg, "sender"), field(cfg, "signature"), url(cfg, "calendar")
    question, alternative, ask = (field(data, k) for k in ("question", "alternative", "ask"))
    for text in (question, alternative):
        require(text.endswith("?") and text.count("?") == 1, "one question required")
    for text in (question, alternative, ask, rec["contact"]):
        require(not re.search(r"@|://|www\.|\b\w+\.[a-z]{2,}\b", text, re.I), "use configured links only")
    require(not re.search(r"@|://|www\.", rec["fact"], re.I), "use a plain-text fact")
    require("?" not in ask, "use a single imperative next step")
    body = (f"Hi {rec['contact']},\n\n{rec['fact']} {question}\n\n{proof}\n{ask}\n"
            f"{calendar}\n\n{signature}")
    return dict(sender=sender, recipient=rec["email"], body=body, subject=field(cfg, "offer").split(". ")[0],
                proof=proof, proof_source=source, source_url=rec["source_url"], question=question,
                alternative=alternative, ask=ask)


def normalize_email(value, domain):
    email = field({"email": value}, "email").lower()
    require(re.fullmatch(r"[a-z0-9_+%-]+(?:\.[a-z0-9_+%-]+)*@[a-z0-9.-]+", email)
            and email.split("@")[1] == domain, "work email must match domain")
    return email


def verify(ctx, rec, data):
    email = normalize_email(data.get("email"), rec["domain"])
    require(rec.get("email", email) == email, "review required")
    check(ctx, rec["domain"], email)
    day = date.fromisoformat(field(data, "verified_date"))
    require(day <= ctx.today, "future verification")
    verdict = field(data, "verification")
    require(verdict in {"valid", "invalid", "catch_all", "accept_all", "unknown", "uncertain"},
            "invalid verification status")
    ctx.claim(rec["domain"], email)
    rec.update(contact=field(data, "contact"), role=field(data, "role"), email=email,
               verification=verdict, verified_date=day.isoformat(), next_date=ctx.today.isoformat(),
               next_action="Prepare draft" if verdict == "valid" else "Review verification manually",
               status="verified" if verdict == "valid" else "qualified")
    if verdict == "invalid":
        ctx.suppress("", email)
        rec.update(suppression=True, status="blocked", next_action=None, next_date=None)


def handle(ctx, action, data):
    require(isinstance(data, dict), "object required")
    if action == "import":
        rows = data.get("rows")
        require(isinstance(rows, list) and rows, "rows required")
        return [research(ctx, row) for row in rows]
    domain = normalize_domain(data.get("domain"))
    rec = account(ctx, domain)
    status, today = rec["status"], ctx.today.isoformat()
    email = rec.get("email", "")
    if action == "replace":
        require(status in {"qualified","blocked","replied","closed"} and email and
                (rec.get("reply") in {"wrong person","bounce"} or rec.get("verification")!="valid")
                and rec.get("reply")!="opt-out", "Not eligible for contact replacement")
        check(ctx,domain)
        notes = field(data,"review")
        for key in ("email","contact","role","verification","verified_date","draft","draft_id","reply","answered"):
            rec.pop(key,None)
        rec.update(status="qualified",approved=False,suppression=False,touches=0,
                   next_action="Verify replacement buyer",next_date=today)
        return save(ctx,rec,"replace",previous_email=email,notes=notes)
    if action != "reply" or data.get("kind") not in {"opt-out", "bounce"}:
        check(ctx, domain, email)
        require(not rec["suppression"] and status != "handed off", "blocked")
    if action == "qualify":
        assessment = priority.sales(ctx,dict(rec,guard="clear"))
        require(priority.can_qualify(ctx,rec,assessment),
                "not eligible for enrichment")
        ctx.claim(domain)
        rec.update(status="qualified", review=field(data, "review"), next_action="Verify buyer and work email",
                   next_date=today)
    elif action == "verify":
        require(status == "qualified", "qualify first")
        verify(ctx, rec, data)
    elif action == "draft":
        require(not (data.keys() & {"sender", "recipient", "signature", "calendar", "body", "profile"}),
                "use configured identity only")
        require(rec.get("verification") == "valid" and
                (status in {"verified", "drafted", "ready"} or
                 (status == "contacted" and rec["next_date"] and rec["next_date"] <= today)),
                "verify first or wait for follow-up")
        rec.update(draft=draft(ctx, rec, data), draft_id=secrets.token_hex(16), approved=False, status="drafted",
                   next_action="Review draft and release checks", next_date=today)
    elif action in {"approve", "contacted"}:
        require(status == ("drafted" if action == "approve" else "ready"), "review draft first")
        require(rec["draft"] == draft(ctx, rec, rec["draft"]), "configuration changed, redraft")
        if action == "approve":
            require(data.get("reviewed") is True, "explicit human review required")
        require(data.get("draft_id") and data["draft_id"] == rec.get("draft_id"), "Review the latest draft first")
        if action == "approve":
            rec.update(status="ready", approved=True, next_action="Manual outreach only")
        else:
            require(rec["approved"] and type(data.get("delivered")) is bool, "approved delivery record required")
            if not rec.get("first_contact"):
                rec.update(first_contact=today, delivered=data["delivered"])
            rec["touches"] += 1
            delay = {1: 4, 2: 5}.get(rec["touches"]) if data["delivered"] else None
            rec.update(status="contacted", approved=False, last_touch=today,
                       next_action="Review follow-up" if delay else None,
                       next_date=business_day(ctx, delay) if delay else None)
            return save(ctx, rec, action, delivered=data["delivered"], draft=rec["draft"])
    elif action == "reply":
        kind = field(data, "kind")
        require(kind in REPLIES, "unknown reply")
        stop = kind in {"opt-out", "bounce"}
        require(stop or (rec["touches"] and status in {"contacted", "ready", "drafted", "replied", "later", "review required"}),
                "no active conversation")
        if stop:
            ctx.suppress(domain if kind=="opt-out" else "", email)
            rec["suppression"] = True
            if kind == "bounce" and rec["touches"] == 1:
                rec["delivered"] = False
        task = REPLIES[kind]
        due = business_day(ctx, 1) if task else None
        if kind in {"later", "out of office"}:
            due = date.fromisoformat(field(data, "date")).isoformat()
            require(due >= today, "past return date")
        rec.update(status="replied" if task else "closed", reply=kind, answered=False, last_touch=today, approved=False,
                   next_action=task, next_date=due)
        if "objection" in data:
            rec["objection"] = field(data, "objection")
        return save(ctx, rec, kind)
    elif action == "task":
        require(status in {"replied","discovery held","opportunity","proposal","won","later","monitor"},
                "No manual task in this stage")
        due = date.fromisoformat(field(data,"next_date")).isoformat()
        require(due >= today, "past next date")
        rec.update(next_action=field(data,"next_action"), next_date=due)
        if status == "replied":
            require(data.get("answered") is True, "Confirm a human handled the reply")
            rec.update(answered=True,last_touch=today)
        return save(ctx,rec,action,notes=field(data,"notes"))
    elif action == "stage":
        target = field(data, "status")
        require(status in STAGES.get(target, set()), "invalid transition")
        notes = field(data, "notes")
        if target == "lost":
            rec.update(loss_reason=field(data, "loss_reason"), next_action=None, next_date=None)
        else:
            due = date.fromisoformat(field(data, "next_date")).isoformat()
            require(due >= today, "past next date")
            rec.update(next_action=field(data, "next_action"), next_date=due)
        value = data.get("expected_value", rec["expected_value"])
        require(type(value) in (int, float) and math.isfinite(value) and value >= 0, "invalid expected value")
        rec.update(status=target, expected_value=value, approved=False, last_touch=today)
        return save(ctx, rec, target, notes=notes)
    elif action == "handoff":
        require(data.get("agreed") is True and status not in {"won", "lost", "closed"}, "agreement required")
        require(rec["touches"]>0, "Handoff requires a conversation")
        ctx.release(domain,email,field(data,"to_profile"),field(data,"to_campaign"))
        rec.update(status="handed off", next_action=None, next_date=None, approved=False)
        return save(ctx,rec,action,to_profile=data["to_profile"],to_campaign=data["to_campaign"])
    else:
        raise ValueError("unknown action")
    return save(ctx, rec, action)
