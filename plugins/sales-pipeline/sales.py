"""Single-operator CRM. Each invocation opens one campaign."""
import argparse
from collections import Counter
from contextlib import closing
import csv
from datetime import date, timedelta
import hmac
import io
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import sys
from types import SimpleNamespace
import onboarding
import priority
import research
import workflow
import workspace

ROOT = Path(__file__).resolve().parent
RESEARCH = {'catalog', 'quote', 'lookup', 'connection', 'batch_quote', 'batch_lookup', 'result','run_plan','reconcile'}
MUSIC = {'outlets','release','outlet','pitch','channel'}
FINANCE = {'targets','entry','revenue'}
ACTIONS = {'replace','import','qualify','verify','draft','approve','contacted','reply','stage','handoff','task'}
HOME = Path(os.environ.get('SALES_HOME', Path.home() / '.sales-pipeline')).resolve()


def slug(value):
    if not re.fullmatch('[a-z][a-z0-9-]{0,62}', value) or value in {'con','prn','aux','nul'} or re.fullmatch('(com|lpt)[0-9]', value):
        raise ValueError('Use lowercase profile and campaign slugs')
    return value


def starter(profile, campaign):
    template = profile if profile in ('personal','team','music') else 'custom'
    config = json.loads((ROOT/'templates'/f'{template}.json').read_text(encoding='utf-8-sig'))
    config.update(profile=profile, campaign=campaign)
    return config


def initialize(folder, profile, campaign, config=None):
    if config is None:
        config = starter(profile, campaign)
    folder.mkdir(parents=True, exist_ok=True, mode=0o700)
    home = folder.parent.parent
    registry = home/'registry.db'
    if not registry.exists() and any(home.glob('*/*/config.json')):
        raise ValueError('Restore missing registry before continuing')
    first = not registry.exists()
    with closing(sqlite3.connect(registry)) as db, db:
        if first:
            db.execute('BEGIN IMMEDIATE')
            db.execute('CREATE TABLE guard (key TEXT PRIMARY KEY, owner TEXT, blocked INTEGER NOT NULL)')
            db.execute('CREATE TABLE salt (id INTEGER PRIMARY KEY, value BLOB)')
            db.execute('INSERT INTO salt VALUES(1,?)', (secrets.token_bytes(32),))
        db.execute('SELECT key,owner,blocked FROM guard LIMIT 0')
        config['registry_id'] = registry_id(db.execute('SELECT value FROM salt WHERE id=1').fetchone())
    path = folder/'config.json'
    with path.open('x', encoding='utf8') as out:
        json.dump(config, out, indent=2, ensure_ascii=False)
    return {'config':str(path)}


def registry_id(row):
    if not row or not isinstance(row[0],bytes) or len(row[0])!=32:
        raise ValueError('Invalid cross-profile registry')
    return hmac.digest(row[0], b'registry', 'sha256').hex()


def guards(ctx):
    db = ctx.db
    row = db.execute('SELECT value FROM registry.salt WHERE id=1').fetchone()
    if registry_id(row)!=ctx.config.get('registry_id'):
        raise ValueError('Registry mismatch. Restore the matching registry')
    key = row[0]
    def digest(text):
        return hmac.digest(key, text.strip().lower().encode(), 'sha256').hex()
    owner = digest(ctx.profile if ctx.profile=='music' else ctx.profile+'/'+ctx.campaign)
    def keys(domain,email):
        return [digest(s) for s in (domain,email) if s]
    def check(domain,email=''):
        result = 'clear'
        for hashed in keys(domain,email):
            row = db.execute('SELECT owner,blocked FROM registry.guard WHERE key=?',(hashed,)).fetchone()
            if row and row['blocked']:
                return 'blocked'
            if row and row['owner'] != owner:
                result = 'review required'
        return result
    def claim(domain,email=''):
        status = check(domain,email)
        if status != 'clear':
            raise ValueError(status)
        for hashed in keys(domain,email):
            db.execute('INSERT OR IGNORE INTO registry.guard VALUES(?,?,0)', (hashed,owner))
    def suppress(domain,email=''):
        for hashed in keys(domain,email):
            db.execute('INSERT OR REPLACE INTO registry.guard VALUES(?,?,1)', (hashed,owner))
    def release(domain,email,profile,campaign):
        target = digest(slug(profile)+'/'+slug(campaign))
        if target==owner or profile=='music':
            raise ValueError('Choose a different sales campaign')
        for hashed in keys(domain,email):
            if db.execute('UPDATE registry.guard SET owner=? WHERE key=? AND owner=? AND blocked=0',
                          (target,hashed,owner)).rowcount!=1:
                raise ValueError('Ownership review required')
    ctx.check,ctx.claim,ctx.suppress,ctx.release = check,claim,suppress,release


def records(ctx):
    return [workflow.account(ctx,row[0]) for row in ctx.db.execute('SELECT domain FROM accounts ORDER BY domain')]


def campaign_action(ctx, action, data):
    parent = ctx.home/ctx.profile
    if action == 'campaigns':
        result = []
        for path in sorted(parent.glob('*/config.json')):
            if path.resolve() != path:
                continue
            cfg = json.loads(path.read_text(encoding='utf-8-sig'))
            if (cfg.get('profile') != ctx.profile or cfg.get('campaign') != path.parent.name
                    or cfg.get('registry_id') != ctx.config['registry_id']):
                raise ValueError('Campaign identity mismatch')
            result.append({k:cfg.get(k,'') for k in ('campaign','target','offer')})
        return result
    if set(data) != {'campaign','target','offer','buyers'} or not isinstance(data['campaign'],str):
        raise ValueError('Provide campaign, target, offer and buyers')
    name = slug(data['campaign'])
    folder = parent/name
    if folder.exists() or folder.is_symlink():
        raise ValueError('Campaign already exists')
    fields = {k:data[k] for k in ('target','offer','buyers')}
    config = onboarding.configure(starter(ctx.profile,name),fields)
    if not all(config[k] for k in fields):
        raise ValueError('Enter a target, offer and at least one buyer role')
    if ctx.mode == 'live':
        initialize(folder,ctx.profile,name,config)
    return dict(campaign=name, saved=ctx.mode=='live', profile=ctx.profile)


def monday(day):
    d = date.fromisoformat(day)
    return str(d-timedelta(days=d.weekday()))


def dashboard(ctx):
    accounts = records(ctx)
    today = str(ctx.today)
    overdue, pause, objections = [], [], Counter()
    groups, by_domain, spend_micro = {}, {}, {}
    stages = ('discovery held', 'opportunity', 'proposal', 'won')
    def group(week, signal):
        key = (week, signal)
        if key not in groups:
            groups[key] = dict(week=week, signal_type=signal,
                contacted=0, delivered=0, positive=0, meetings=0, opportunities=0,
                proposals=0, wins=0, spend_usd=0)
        return groups[key]
    for r in accounts:
        domain = r['domain']
        status = r.get('status')
        r['guard'] = ctx.check(domain, r.get('email') or '')
        r.update(priority.sales(ctx,r))
        r['can_qualify'] = priority.can_qualify(ctx,r,r)
        if workspace.overdue(r,today):
            overdue.append(domain)
            if status == 'replied' and not r.get('answered') and r.get('reply') not in ('later', 'out of office'):
                pause.append('Overdue response')
        if r.get('objection'):
            objections[r['objection']] += 1
        if r['guard'] != 'clear' and not r.get('suppression') and status != 'handed off':
            pause.append('Ownership or suppression conflict')
        first = r.get('first_contact')
        week = 'Uncontacted'
        if first:
            try:
                week = monday(first)
            except (TypeError, ValueError):
                pass
        g = group(week, r.get('signal_type') or 'Unknown')
        by_domain[domain] = g
        if first:
            g['contacted'] += 1
            delivered = bool(r.get('delivered'))
            g['delivered'] += int(delivered)
            history = r.get('history') if isinstance(r.get('history'), list) else []
            events = {h.get('event') for h in history if isinstance(h, dict)}
            g['positive'] += int(delivered and ('interested' in events or r.get('reply') == 'interested'))
            achieved = set(events)
            if status in stages:
                achieved.update(stages[:stages.index(status) + 1])
            for field, event in [('meetings', 'discovery held'), ('opportunities', 'opportunity'),
                                 ('proposals', 'proposal'), ('wins', 'won')]:
                g[field] += int(event in achieved)
    email_checks = Counter()
    for row in ctx.db.execute("""SELECT domain,charged_micro,status,operation,
            CASE WHEN operation='verify' THEN result END AS verdict
            FROM research WHERE campaign=?""", (ctx.campaign,)):
        if row['operation'] == 'verify' and row['status'] == 'done':
            try:
                output = json.loads(row['verdict'] or '{}')['result']['output']
                status = output['status']
                valid = status == 'valid' and output.get('valid') is True
            except (ValueError, KeyError, TypeError):
                status, valid = None, False
            email_checks['valid' if valid else 'catch_all' if status == 'catch_all' else 'other'] += 1
        g = by_domain.get(row['domain']) or group('Unattributed', 'Discovery')
        key = (g['week'], g['signal_type'])
        spend_micro[key] = spend_micro.get(key, 0) + (row['charged_micro'] or 0)
        if row['status'] not in ('done', 'resolved'):
            pause.append('Review unresolved research')
    for g in groups.values():
        key = (g['week'], g['signal_type'])
        if key in spend_micro:
            g['spend_usd'] = spend_micro[key] / 1_000_000
    cutoff = str(ctx.today - timedelta(days=6))
    bounces = 0
    for r in accounts:
        history = r.get('history') if isinstance(r.get('history'), list) else []
        if any(isinstance(h, dict) and h.get('event') == 'bounce'
               and isinstance(h.get('date'), str) and cutoff <= h['date'] <= today
               for h in history):
            bounces += 1
    if bounces >= 2:
        pause.append('Repeated bounces')
    for g in groups.values():
        for metric, n, d in [('positive_rate', 'positive', 'delivered'),
                             ('meeting_rate', 'meetings', 'contacted'),
                             ('cost_per_meeting', 'spend_usd', 'meetings')]:
            g[metric] = g[n] / g[d] if g[d] else None
    recommendation = f'Resolve {len(overdue)} overdue actions before adding accounts.' if overdue else (
        f'Review the leading objection before changing the opener ({objections.most_common(1)[0][1]} recorded).' if objections else
        f'Review replies individually before changing targeting ({sum(g["contacted"] for g in groups.values())} accounts contacted).')
    weekly = dict(groups=list(groups.values()), overdue=overdue, objections=dict(objections.most_common(3)), recommendation=recommendation)
    accounts.sort(key=lambda r: (r.get('status') != 'replied', r.get('next_date') or '9999', r['domain']))
    return dict(profile=ctx.profile, campaign=ctx.campaign, today=today, config=ctx.config,
                accounts=accounts, email_checks=email_checks, weekly=weekly, pause=sorted(set(pause)))


def export(ctx):
    out = io.StringIO()
    writer = csv.writer(out)
    writer.writerow(['Email','First Name','Last Name','Job Title','Company Domain Name'])
    for r in records(ctx):
        if (r.get('verification')!='valid' or r.get('suppression') or r['status'] not in
                ('verified','drafted','ready','contacted','replied','discovery held','opportunity','proposal','won','later')
                or ctx.check(r['domain'],r.get('email'))!='clear'):
            continue
        first,_,last = r['contact'].partition(' ')
        writer.writerow(["'"+v if v.lstrip().startswith(('=','+','-','@')) else v for v in [r['email'],first,last,r['role'],r['domain']]])
    return out.getvalue()


def run(profile,campaign,mode,budget,action,data,*,home=None):
    home = HOME if home is None else home
    if mode not in ('dry','live') or not isinstance(data,dict) or (
            str(budget) != '0' and action not in ('quote','lookup','batch_quote','batch_lookup','run_plan')):
        raise ValueError('Use dry or live mode, budget 0 and an object payload')
    ceiling = research.micro_usd(str(budget)) if str(budget) != '0' else 0
    if profile=='music' and action in ACTIONS|{'export','odoo','lead','leads','prospect','campaigns','create_campaign'}:
        raise ValueError('Use release and outlet actions for Music label')
    if profile!='music' and action in MUSIC:
        raise ValueError('Music actions require music')
    folder = home/slug(profile)/slug(campaign)
    if folder.resolve() != folder or any((folder/f).is_symlink() for f in ('config.json','crm.db')):
        raise ValueError('Unexpected campaign path')
    if action=='init':
        if mode=='dry':
            return {'would_create':str(folder)}
        home.mkdir(exist_ok=True,mode=0o700)
        return initialize(folder,profile,campaign)
    path = folder/'config.json'
    if action=='profile' and not path.exists():
        config = starter(profile,campaign)
        return dict(initialized=False,config=config,**onboarding.readiness(config))
    config = json.loads(path.read_text(encoding='utf-8-sig'))
    if config['profile']!=profile or config['campaign']!=campaign:
        raise ValueError('Profile mismatch')
    if action=='profile':
        return dict(initialized=True,config={k:v for k,v in config.items() if k!='registry_id'},
                    **onboarding.readiness(config))
    if action=='configure':
        updated = onboarding.configure(config,data)
        if mode=='live':
            tmp = path.with_suffix('.tmp')
            with tmp.open('x',encoding='utf8') as out:
                json.dump(updated,out,indent=2,ensure_ascii=False)
            tmp.replace(path)
        return {'saved':mode=='live', **onboarding.readiness(updated)}
    registry = home/'registry.db'
    if not registry.is_file():
        raise ValueError('Cross-profile registry unavailable')
    today = date.today()
    source = folder/'crm.db'
    with closing(sqlite3.connect(source if mode=='live' or source.exists() else ':memory:', isolation_level=None,uri=True)) as db:
        db.row_factory = sqlite3.Row
        db.execute('ATTACH DATABASE ? AS registry',(registry.as_uri()+'?mode=rw',))
        ctx = SimpleNamespace(db=db,home=home,profile=profile,campaign=campaign,config=config,today=today,mode=mode,budget=ceiling)
        guards(ctx)
        if action not in ('lookup','batch_lookup','run_plan') or mode=='dry':
            db.execute('BEGIN IMMEDIATE')
        db.execute('CREATE TABLE IF NOT EXISTS accounts(domain TEXT PRIMARY KEY,campaign TEXT NOT NULL,record TEXT NOT NULL)')
        research.setup(db)
        if action=='summary':
            return workspace.summary(ctx,records(ctx))
        if action=='reconcile':
            result = research.reconcile(ctx,records(ctx))
        elif action in ('campaigns','create_campaign'):
            result = campaign_action(ctx,action,data)
        elif action=='leads':
            result = sorted(dashboard(ctx)['accounts'],key=priority.rank)
        elif action=='prospect':
            import prospects
            result = prospects.handle(ctx,action,data)
        elif action in MUSIC:
            import music
            result = music.queue(ctx,data) if action=='outlets' else music.handle(ctx,action,data)
        elif action in FINANCE:
            import finance
            result = finance.handle(ctx,action,data)
        elif action=='odoo':
            import odoo
            result = odoo.export(ctx,records(ctx))
        elif action in ('lead','check'):
            domain = workflow.normalize_domain(data.get('domain'))
            if action=='lead':
                result = workflow.account(ctx,domain)
                result['guard'] = ctx.check(domain,result.get('email',''))
                result.update(priority.sales(ctx,result))
                result['can_qualify'] = priority.can_qualify(ctx,result,result)
            else:
                email = workflow.normalize_email(data['email'],domain) if 'email' in data else ''
                result = {'guard':ctx.check(domain,email)}
        elif action=='ledger':
            result = [dict(row) for row in db.execute('SELECT request_id,domain,operation,provider,charged_micro,day,status,call_id FROM research WHERE campaign=?',(campaign,))]
        elif action=='resolve':
            if data.get('confirmed_zero_cost') is not True or not isinstance(data.get('request_id'),str):
                raise ValueError('Check treg calls and confirm zero cost first')
            changed = db.execute("""UPDATE research SET status='resolved',charged_micro=0
                WHERE campaign=? AND request_id=? AND status IN ('pending','review')
                AND coalesce(charged_micro,0)=0""",(campaign,data['request_id'])).rowcount
            if not changed:
                raise ValueError('No matching unresolved zero-cost request')
            result = {'resolved':data['request_id']}
        elif action in RESEARCH:
            result = research.handle(ctx,action,data)
        elif action=='export':
            result = export(ctx)
        elif action in ('weekly','dashboard','today'):
            result = dashboard(ctx)
            if action == 'dashboard' and profile != 'music' and data.get('preview_emails') is True:
                research.preview_emails(ctx, result)
            if profile=='music':
                import music
                result['outlets'] = music.queue(ctx,{})
                if db.execute('SELECT 1 FROM releases WHERE campaign=?',(campaign,)).fetchone():
                    result['weekly']['channels'] = music.handle(ctx,'channel',{})['channels']
            if action in ('weekly','dashboard'):
                import finance
                report = finance.handle(ctx,'revenue',{'month':str(today)[:7]})
                fields = ('month','target_inr','max_spend_inr','agreed_fees_inr','cash_collected_inr',
                          'pending_royalties_inr','direct_costs_inr','contribution_inr','hours',
                          'available_hours','contribution_per_hour_inr','net_performance_income_inr')
                result['weekly']['finance'] = {key:report[key] for key in fields}
            if action=='weekly':
                result = result['weekly']
            elif action=='today' and profile=='music':
                result = dict(today=result['today'],outlets=result['outlets'],pause=result['pause'])
            elif action=='today':
                fields = ('domain','status','score','next_action','next_date','guard','reply','source_url','signal_date',
                          'temperature','priority_score','priority_reason','priority_action')
                result = dict(today=result['today'],pause=result['pause'],accounts=[
                    {k:r.get(k) for k in fields} for r in result['accounts']
                    if (r.get('next_date') and r['next_date']<=str(today)) or
                    (r['status']=='replied' and not r.get('answered') and r.get('reply') not in ('later','out of office'))],
                    research=[{k:r.get(k) for k in fields} for r in sorted(result['accounts'],key=priority.rank)
                              if r['temperature'] in ('hot','warm') and r['status'] in ('archived','monitor','researched')])
        elif action in ACTIONS:
            if action in ('approve','contacted') and dashboard(ctx)['pause']:
                raise ValueError('Outreach paused. Review dashboard')
            result = workflow.handle(ctx,action,data)
        else:
            raise ValueError('Unknown action')
        if mode=='live':
            db.commit()
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('profile','campaign','budget','workspace-id'):
        parser.add_argument('--'+name)
    parser.add_argument('--mode',choices=('dry','live'))
    parser.add_argument('action',choices=sorted(ACTIONS|RESEARCH|MUSIC|FINANCE|{'workspace','campaigns','create_campaign','prospect','leads','odoo','init','profile','configure','dashboard','today','lead','check','weekly','export','serve','open','ledger','resolve'}))
    parser.add_argument('file',nargs='?')
    args = parser.parse_args(['open'] if getattr(sys,'frozen',False) and len(sys.argv)==1 else None)
    directory = workspace.Directory(HOME,run,slug)
    home = HOME
    if args.action=='workspace':
        print(json.dumps(directory.listing(),indent=2))
        return
    if args.workspace_id:
        if args.profile or args.campaign:
            parser.error('Choose either --workspace-id or --profile and --campaign')
        home,args.profile,args.campaign = directory.resolve(args.workspace_id)
    if bool(args.profile) != bool(args.campaign):
        parser.error('Select both profile and campaign or use workspace')
    if args.action in ('serve','open'):
        import server
        if args.budget not in (None,'0') or args.mode=='dry' or (args.action=='serve' and args.mode!='live'):
            raise ValueError('Use budget 0 for the local CRM and live mode for serve')
        if args.profile:
            directory.select(home,slug(args.profile),slug(args.campaign))
        server.serve(directory.execute, launch=args.action=='open')
        return
    if not args.profile or args.budget is None:
        parser.error('Use workspace to select a campaign, then supply --budget')
    data = {}
    if args.file:
        data = json.load(sys.stdin) if args.file=='-' else json.loads(Path(args.file).read_text(encoding='utf-8-sig'))
    result = run(args.profile,args.campaign,args.mode or 'dry',args.budget,args.action,data,home=home)
    if args.action in ('export','odoo'):
        sys.stdout.buffer.write(result.encode('utf8'))
    else:
        print(json.dumps(result,indent=2))


if __name__=='__main__':
    if os.name=='posix':
        os.umask(0o077)
    try:
        main()
    except PermissionError:
        sys.exit("Access denied. Use the original OS account and SALES_HOME. Grant the agent access to that private folder before retrying. Do not create a second registry.")
    except (ValueError,KeyError,TypeError,OSError,sqlite3.Error,RuntimeError) as exc:
        sys.exit(str(exc))
