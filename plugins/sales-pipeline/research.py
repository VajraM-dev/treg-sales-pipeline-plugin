"""Read-only Treg discovery. The provider's :free route is the spending boundary."""
import hashlib
import json
import os
import subprocess
from datetime import date, timedelta
from pathlib import Path

import workflow


TOOLS = {
    "discover": "treg.companies.search",
    "monitor": "treg.companies.news",
    "buyer": "treg.people.search",
    "email": "treg.people.email.find",
    "verify": "treg.people.email.verify",
}


def setup(db):
    db.execute("""CREATE TABLE IF NOT EXISTS research (
        campaign TEXT NOT NULL, request_id TEXT PRIMARY KEY, domain TEXT NOT NULL,
        operation TEXT NOT NULL, provider TEXT NOT NULL, charged_micro INTEGER,
        day TEXT NOT NULL, status TEXT NOT NULL, result TEXT, call_id TEXT)""")


def _treg(*args, body=None):
    # Never let an implicitly searched working directory supply treg.exe on Windows.
    paths = (Path(p) / ("treg.exe" if os.name == "nt" else "treg")
             for p in os.get_exec_path() if os.path.isabs(p))
    exe = next((p for p in paths if p.is_file() and os.access(p, os.X_OK)), None)
    if not exe:
        raise ValueError("Install Treg and run treg login")
    try:
        output = subprocess.run(
            [exe, "--json", *args], input=b"" if body is None else json.dumps(body).encode(),
            capture_output=True, timeout=90, check=True,
        )
        result = json.loads(output.stdout)
    except (OSError, subprocess.SubprocessError, ValueError) as exc:
        raise ValueError("Treg failed. Check treg whoami and treg calls. No paid fallback.") from exc
    if not isinstance(result, dict):
        raise ValueError("Unexpected Treg response")
    return result


def _text(value):
    if not isinstance(value, str) or not value.strip() or len(value) > 500 or not value.isprintable():
        raise ValueError("Expected non-empty text of at most 500 characters")
    return value.strip()


def _request(ctx, op, domain, inputs):
    if not isinstance(inputs, dict):
        raise ValueError("inputs must be an object")
    fields = {"discover": {"q", "limit"}, "monitor": {"from", "limit"},
              "buyer": {"title"}, "email": {"full_name"}, "verify": {"email"}}
    if inputs.keys() - fields[op]:
        raise ValueError("Unexpected input for " + op)
    limit = inputs.get("limit", 5)
    if type(limit) is not int or not 1 <= limit <= 5:
        raise ValueError("Request 1 to 5 rows")
    if op == "discover":
        if domain != "":
            raise ValueError("Use q for discovery")
        return {"q": _text(inputs.get("q")), "limit": limit}

    record = workflow.account(ctx, domain)
    email = ""
    if op == "monitor":
        if record["status"] not in ("monitor", "qualified"):
            raise ValueError("News requires a monitored or qualified account")
        start = _text(inputs.get("from", (ctx.today - timedelta(days=90)).isoformat()))
        body = {"domain": domain, "from": date.fromisoformat(start).isoformat(), "limit": limit}
    elif record["status"] != "qualified" or record.get("email"):
        raise ValueError("Enrichment needs a qualified account without an existing contact")
    elif op == "buyer":
        body = {"company_domain": domain, "title": _text(inputs.get("title")), "limit": 1}
    elif op == "email":
        body = {"domain": domain, "full_name": _text(inputs.get("full_name"))}
    else:
        email = workflow.normalize_email(_text(inputs.get("email")), domain)
        body = {"email": email}
    if ctx.check(domain, email) != "clear":
        raise ValueError("Ownership or suppression check not clear")
    return body


def _digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def handle(ctx, action, data):
    if action == "connection":
        identity = _treg("whoami")
        if identity.get("registry") != "https://treg.to":
            raise ValueError("Use the official Treg registry")
        team = _text(identity.get("team"))
        balance = _treg("balance","--org",team)
        catalog = _treg("catalog","search","--free","--limit","1","--org",team,"company search")
        return dict(team=team,balance_usd=balance["balance_usd"],free_catalog_matches=catalog["total"])
    if action == "catalog":
        return _treg("catalog", "search", "--free", "--limit", "5", "--", _text(data.get("query")))
    op = _text(data.get("operation"))
    if action not in ("quote", "lookup") or op not in TOOLS:
        raise ValueError("Unknown research action or operation")
    if data.keys() - {"operation", "inputs", "domain", "approved", "approval_id"}:
        raise ValueError("Unexpected research fields")
    if action == "lookup" and (ctx.mode != "live" or data.get("approved") is not True):
        raise ValueError("Lookup requires live mode and explicit approval")
    domain = workflow.normalize_domain(data.get("domain")) if op != "discover" else data.get("domain", "")
    body = _request(ctx, op, domain, data.get("inputs", {}))
    identity = _treg("whoami")
    if identity.get("registry") != "https://treg.to":
        raise ValueError("Use the official Treg registry")
    team = _text(identity.get("team"))
    endpoint = _treg("catalog","get",TOOLS[op],"--org",team).get("endpoint") or {}
    remaining = (endpoint.get("daily_free") or {}).get("left")
    if type(remaining) is not int or remaining < 1:
        raise ValueError("No confirmed free allowance. Use manual import.")
    provider = TOOLS[op] + ":free"
    day = ctx.today.isoformat()
    key = _digest([ctx.profile, ctx.campaign, team, provider, body, day if op == "monitor" else None])
    approval = _digest([key, day, ctx.budget])
    if action == "quote":
        return dict(team=team, provider=provider, inputs=body, max_calls=1, free_remaining=remaining,
                    unit_micro=0, total_micro=0, approval_id=approval, day=day)
    if data.get("approval_id") != approval:
        raise ValueError("Quote required for today's exact request and active team")
    db = ctx.db
    if db.in_transaction:
        raise ValueError("Lookup requires an independent ledger transaction")
    _request(ctx, op, domain, data.get("inputs", {}))
    if db.execute("SELECT 1 FROM research WHERE status NOT IN ('done','resolved') LIMIT 1").fetchone():
        raise ValueError("Review unresolved research in ledger before proceeding")
    # Persist intent before I/O. A timeout or crash must never silently trigger a second call.
    inserted = db.execute("""INSERT INTO research
        (campaign,request_id,domain,operation,provider,day,status)
        VALUES (?,?,?,?,?,?,'pending') ON CONFLICT(request_id) DO NOTHING""",
        (ctx.campaign, key, domain, op, provider, day)).rowcount
    db.commit()
    if not inserted:
        status, result = db.execute("SELECT status,result FROM research WHERE request_id=?", (key,)).fetchone()
        if status != "done":
            raise ValueError("Unresolved lookup. Review treg calls before proceeding.")
        return json.loads(result)

    response = _treg("call", provider, "--org", team, "--method", "POST", "--data", "@-",
                     "-H", "Idempotency-Key: " + key, body=body)
    meta = response.get("_treg")
    result = response.get("result")
    if not isinstance(meta, dict) or not isinstance(result, dict):
        raise ValueError("Unexpected response. Review treg calls.")
    cost = meta.get("charged_micro")
    if type(cost) is not int or not 0 <= cost < 2**63:
        cost = None
    route = result.get("_treg")
    route = route if isinstance(route, dict) else {}
    served = route.get("served_by")
    valid = (cost == 0 and meta.get("http_status") == 200 and "output" in result
             and route.get("outcome") != "pending")
    result.pop("raw", None)
    db.execute("""UPDATE research SET status=?, provider=?, charged_micro=?, call_id=?, result=?
                  WHERE request_id=?""",
               ("done" if valid else "review", served if isinstance(served, str) else provider,
                cost, str(meta.get("call_id", "")), json.dumps(response), key))
    db.commit()
    if not valid:
        raise ValueError("Unconfirmed free result. Review ledger and treg calls. No paid fallback.")
    return response
