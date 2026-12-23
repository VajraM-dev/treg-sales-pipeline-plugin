"""Free Treg discovery by default. Paid routes require both spending ceilings."""
import hashlib
import json
import os
import re
from decimal import Decimal
import subprocess
from datetime import date, timedelta
from pathlib import Path

import workflow
import priority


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


def micro_usd(value):
    if not isinstance(value, str) or not re.fullmatch(r'[0-9]{1,9}(?:\.[0-9]{1,6})?', value):
        raise ValueError("Use a USD decimal string with at most six fractional digits")
    amount = int(Decimal(value) * 1_000_000)
    if amount <= 0:
        raise ValueError("Use budget 0 for free research")
    return amount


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
    import prospects
    prospects.eligible(ctx,record)
    if op == "monitor":
        start = _text(inputs.get("from", (ctx.today - timedelta(days=90)).isoformat()))
        body = {"domain": domain, "from": date.fromisoformat(start).isoformat(), "limit": limit}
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


def _active_team():
    identity = _treg('whoami')
    if identity.get('registry') != 'https://treg.to':
        raise ValueError('Official registry required')
    return _text(identity.get('team'))


def _keys(ctx, team, operation, body):
    return [_digest([ctx.profile,ctx.campaign,team,TOOLS[operation]+suffix,body,None])
            for suffix in ('',':free')]


def preview_emails(ctx, board):
    """Join completed research for display only, after computing eligibility and priority."""
    results = {}
    for row in ctx.db.execute("""SELECT request_id,domain,operation,day,result FROM research
            WHERE campaign=? AND operation IN ('email','verify') AND status='done'""", (ctx.campaign,)):
        try:
            output = json.loads(row['result'])['result']['output']
        except (ValueError, TypeError, KeyError):
            continue
        if isinstance(output, dict):
            results[row['request_id']] = (row, output)
    if not any(row['operation']=='email' for row,_ in results.values()):
        return
    try:
        team = _active_team()
    except ValueError:
        board['email_warning'] = 'Research addresses unavailable. Check your Treg login and team.'
        return

    def matches(operation, body):
        for key in _keys(ctx, team, operation, body):
            if key in results:
                row, output = results[key]
                if row['domain'] == domain and row['operation'] == operation:
                    yield row['day'], output

    matched = False
    for account in board['accounts']:
        domain = account['domain']
        if account['temperature'] == 'blocked':
            continue
        for person in account.get('contacts', []):
            name = person.get('contact', '')
            names = {name, name.removeprefix('Dr. ')}
            found = [out for n in names if n for _,out in matches('email',dict(domain=domain,full_name=n))]
            if not found:
                continue
            matched = True
            addresses = {o['email'].strip().lower() for o in found if isinstance(o.get('email'),str) and o['email'].strip()}
            if len(addresses) != 1:
                continue
            email = addresses.pop()
            try:
                host = workflow.normalize_domain(email.partition('@')[2])
                workflow.normalize_email(email, host)
            except ValueError:
                continue
            if (person.get('email',email) != email or ctx.check(domain,email) != 'clear'
                    or ctx.check(host,email) != 'clear'):
                continue
            preview = dict(email=email, status='Different domain' if host != domain else 'Unchecked')
            checks = list(matches('verify',dict(email=email))) if host == domain else []
            if checks:
                labels = {'Provider valid' if o.get('status')=='valid' and o.get('valid') is True
                          else 'Catch-all' if o.get('status')=='catch_all' else 'Review required'
                          for _,o in checks}
                preview.update(status=labels.pop() if len(labels)==1 else 'Conflicting checks',
                               day=max(day for day,_ in checks))
            person['research_email'] = preview
            if preview['status'] == 'Provider valid' and not person.get('verification'):
                candidate = dict(person, email=email, verification='valid', verified_date=preview['day'])
                projected = priority.sales(ctx, dict(account, contacts=[*account['contacts'], candidate]))
                if projected['priority_score'] > account['priority_score']:
                    account['priority_if_confirmed'] = projected['priority_score']
    if not matched and any(a.get('contacts') for a in board['accounts']):
        board['email_warning'] = 'No exact research matches for these contacts and the active Treg team.'


def reconcile(ctx, rows):
    """Recover missing verdicts only from an exact, completed lookup for the active team."""
    team = _active_team()
    changes = []
    for row in rows:
        domain = row['domain']
        if row.get('suppression') or row.get('status') == 'handed off':
            continue
        for person in row.get('contacts',[]):
            if not person.get('email') or person.get('verification'):
                continue
            email = workflow.normalize_email(person['email'],domain)
            workflow.check(ctx,domain,email)
            keys = _keys(ctx,team,'verify',{'email':email})
            matches = ctx.db.execute("""SELECT day,result,request_id FROM research
                WHERE campaign=? AND domain=? AND operation='verify' AND status='done'
                AND request_id IN (?,?) ORDER BY day DESC,rowid DESC""",
                (ctx.campaign,domain,*keys)).fetchall()
            if not matches:
                continue
            day,_,key = matches[0]
            outcomes = [json.loads(record[1])['result']['output'] for record in matches]
            if not all(isinstance(o,dict) and o.get('valid') is True and o.get('status')=='valid'
                       for o in outcomes) or date.fromisoformat(day)>ctx.today:
                continue
            person.update(verification='valid',verified_date=day,verification_request_id=key)
            workflow.save(ctx,row,'verification recovered',request_id=key)
            changes.append(dict(domain=domain,verified_date=day,request_id=key))
    return dict(saved=ctx.mode=='live',matches=changes)


def run_plan(ctx, data):
    """One user-authorized stage, never an automatic retry or a new allocation."""
    if ctx.mode != 'live' or data.get('approved') is not True:
        raise ValueError('Explicit authorization and live mode required')
    route = 'paid' if ctx.budget else 'free'
    if data.get('route') != route or set(data) != {'route','requests','approved'}:
        raise ValueError('Match the approved route and campaign ceiling')
    items = data['requests']
    if not isinstance(items,list) or not 1 <= len(items) <= 5 or not all(isinstance(i,dict) for i in items):
        raise ValueError('Supply one to five requests')
    if ctx.budget:
        spent = ctx.db.execute('SELECT coalesce(sum(charged_micro),0) FROM research WHERE campaign=?',
                               (ctx.campaign,)).fetchone()[0]
        share = (ctx.budget-spent)//len(items)
        if share <= 0:
            raise ValueError('Campaign budget exhausted')
        cap = f'{share//1000000}.{share%1000000:06d}'
        items = [{'max_cost_usd':cap, **item} for item in items]
    return batch(ctx,'run_plan',{'requests':items})


def batch(ctx, action, data):
    requests = data.get("requests")
    execute = action == "batch_lookup"
    if (not isinstance(requests, list) or not 1 <= len(requests) <= 5 or
            any(not isinstance(item,dict) or set(item)-{"domain","operation","inputs","max_cost_usd"}
                for item in requests) or set(data)-{"requests","approved","approval_id"}):
        raise ValueError("Supply one to five research requests")
    if execute and (ctx.mode != "live" or data.get("approved") is not True):
        raise ValueError("A live batch requires explicit approval")
    quotes = [handle(ctx,"quote",item) for item in requests]
    ids = [q["approval_id"] for q in quotes]
    if len(set(ids)) != len(ids) or len({q["team"] for q in quotes}) != 1:
        raise ValueError("Use distinct requests and one Treg team")
    total = sum(q["total_micro"] for q in quotes)
    if ctx.budget and total + quotes[-1]["spent_micro"] > ctx.budget:
        raise ValueError("Batch exceeds campaign budget")
    if not ctx.budget:
        for q in quotes:
            needed = sum(other["provider"] == q["provider"] and not other["cached"] for other in quotes)
            if needed > q["free_remaining"]:
                raise ValueError("Insufficient free allowance for this batch")
    approval = _digest(ids)
    if action=='batch_quote':
        return dict(quotes=quotes, total_micro=total, approval_id=approval)
    if execute and data.get("approval_id") != approval:
        raise ValueError("Quote the exact batch again")
    # Each call rechecks identity, account guards and spend under its own ledger lock.
    return [handle(ctx,"lookup",dict(item,approved=True,approval_id=token))
            for item,token in zip(requests,ids)]


def handle(ctx, action, data):
    if action == 'run_plan':
        return run_plan(ctx,data)
    if action in ("batch_quote","batch_lookup"):
        return batch(ctx,action,data)
    if action == "result":
        row = ctx.db.execute("SELECT result FROM research WHERE request_id=? AND campaign=? AND status='done'",
                             (_text(data.get("request_id")),ctx.campaign)).fetchone()
        if not row:
            raise ValueError("No completed lookup in this campaign")
        return json.loads(row[0])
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
    if data.keys() - {"operation", "inputs", "domain", "approved", "approval_id", "max_cost_usd"}:
        raise ValueError("Unexpected research fields")
    cap = micro_usd(data["max_cost_usd"]) if "max_cost_usd" in data else 0
    if bool(cap) != bool(ctx.budget) or cap > ctx.budget:
        raise ValueError("Paid calls require a campaign budget and a matching per-call limit")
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
    if cap and (endpoint.get("kind") != "routed" or endpoint.get("id") != TOOLS[op]):
        raise ValueError("Cannot confirm a capped Treg route")
    if not cap and (type(remaining) is not int or remaining < 1):
        raise ValueError("No confirmed free allowance. Use manual import.")
    provider = TOOLS[op] + ("" if cap else ":free")
    day = ctx.today.isoformat()
    key = _digest([ctx.profile, ctx.campaign, team, provider, body, day if op == "monitor" else None])
    approval = _digest([key, day, ctx.budget, cap])
    db = ctx.db
    if action == "lookup":
        if data.get("approval_id") != approval:
            raise ValueError("Quote required for today's exact request and active team")
        if db.in_transaction:
            raise ValueError("Lookup requires an independent ledger transaction")
    try:
        if action == "lookup":
            db.execute("BEGIN IMMEDIATE")
            _request(ctx, op, domain, data.get("inputs", {}))
        return _reserve(ctx, action, op, domain, team, provider, body, key, approval, day, remaining, cap)
    finally:
        if action == "lookup" and db.in_transaction:
            db.rollback()


def _reserve(ctx, action, op, domain, team, provider, body, key, approval, day, remaining, cap):
    db = ctx.db
    if db.execute("SELECT 1 FROM research WHERE status NOT IN ('done','resolved') LIMIT 1").fetchone():
        raise ValueError("Review unresolved research in ledger before proceeding")
    cached = db.execute("SELECT result FROM research WHERE request_id=? AND status='done'", (key,)).fetchone()
    spent = db.execute("SELECT coalesce(sum(charged_micro),0) FROM research WHERE campaign=?", (ctx.campaign,)).fetchone()[0]
    if cap and not cached and spent + cap > ctx.budget:
        raise ValueError("Campaign budget exhausted or insufficient for this request")
    if action == "quote":
        return dict(team=team, provider=provider, inputs=body, max_calls=1, free_remaining=remaining,
                    unit_micro=cap, total_micro=0 if cached else cap, cached=bool(cached),
                    spent_micro=spent, budget_micro=ctx.budget, approval_id=approval, day=day)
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

    headers = ["-H", f"X-Treg-Route-Max-Cost: {cap//1000000}.{cap%1000000:06d}"] if cap else []
    response = _treg("call", provider, "--org", team, "--method", "POST", "--data", "@-", *headers,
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
    valid = (cost is not None and cost <= cap and meta.get("http_status") == 200 and "output" in result
             and route.get("outcome") != "pending")
    result.pop("raw", None)
    db.execute("""UPDATE research SET status=?, provider=?, charged_micro=?, call_id=?, result=?
                  WHERE request_id=?""",
               ("done" if valid else "review", served if isinstance(served, str) else provider,
                cost, str(meta.get("call_id", "")), json.dumps(response), key))
    db.commit()
    if not valid:
        raise ValueError("Unconfirmed result. Review ledger and treg calls. No automatic retries.")
    return response
