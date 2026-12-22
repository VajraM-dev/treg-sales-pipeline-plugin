"""One local dashboard. Only opaque IDs from the configured roots select a database."""
from collections import Counter
from hashlib import sha256
import os
from pathlib import Path
import sqlite3


def overdue(row, today):
    return (row.get('status') not in ('archived','closed','lost','won','handed off','blocked','opted_out')
            and not row.get('suppression') and row.get('guard','clear') == 'clear'
            and bool(row.get('next_date') and row['next_date'] < today))


def summary(ctx, rows):
    people = {}
    for row in rows:
        row['guard'] = ctx.check(row['domain'],row.get('email') or '')
        for person in [*row.get('contacts', []), row]:
            if not person.get('contact'):
                continue
            email = person.get('email','')
            key = (row['domain'], ' '.join(person['contact'].casefold().split()))
            people[key] = bool(email and person.get('verification') == 'valid'
                               and ctx.check(row['domain'],email) == 'clear'
                               and not row.get('suppression'))
    spend, pending = ctx.db.execute("""
        SELECT coalesce(sum(charged_micro),0),
               count(*) FILTER(WHERE status NOT IN ('done','resolved'))
        FROM research WHERE campaign=?""",(ctx.campaign,)).fetchone()
    outlets = []
    release = False
    if ctx.profile == 'music':
        import music
        outlets = music.queue(ctx,{})
        release = bool(ctx.db.execute('SELECT 1 FROM releases WHERE campaign=?',(ctx.campaign,)).fetchone())
    return dict(offer=ctx.config.get('offer',''),target=ctx.config.get('target',''),
                accounts=len(rows),contacts=len(people),verified=sum(people.values()),
                outlets=len(outlets),release=release,spend_micro=spend,unresolved=pending,
                overdue=sum(overdue(r,str(ctx.today)) for r in rows+outlets))


def identifier(home,profile,campaign):
    return sha256(os.fsencode(os.path.normcase(str(home/profile/campaign)))).hexdigest()[:24]


class Directory:
    def __init__(self, home, run, slug):
        self.run, self.slug, self.selected = run, slug, None
        self.roots = [(home,'Primary')]
        if 'SALES_HOME' not in os.environ and home == (Path.home()/'.sales-pipeline').resolve():
            self.roots.append((Path.home()/'.sales-pipeline-releases','Releases'))

    def index(self):
        entries, warnings = {}, []
        for home,label in self.roots:
            try:
                if not home.exists():
                    continue
                if home.resolve() != home or (home/'registry.db').is_symlink():
                    raise ValueError()
                profiles = list(home.iterdir())
            except (OSError,ValueError):
                warnings.append(f'{label} storage unavailable. Check folder access.')
                continue
            for p in profiles:
                try:
                    if not p.is_dir() or p.resolve()!=p:
                        continue
                    profile = self.slug(p.name)
                    folders = list(p.iterdir())
                except ValueError:
                    continue
                except OSError:
                    warnings.append(f'{label}: cannot read profile {p.name}. Check folder access.')
                    continue
                for f in folders:
                    try:
                        if not f.is_dir() or f.resolve()!=f or not (f/'config.json').is_file():
                            continue
                        campaign = self.slug(f.name)
                        entries[identifier(home,profile,campaign)] = (home,profile,campaign,label)
                    except ValueError:
                        continue
                    except OSError:
                        warnings.append(f'{label}: inaccessible campaign under {profile}.')
        return entries,warnings

    def resolve(self, key):
        entries,_ = self.index()
        if not isinstance(key,str) or key not in entries:
            raise ValueError('Campaign unavailable. Refresh the workspace and select a listed campaign.')
        return entries[key][:3]

    def select(self,home,profile,campaign):
        key = identifier(home,profile,campaign)
        self.resolve(key)
        self.selected = key

    def listing(self):
        entries,warnings = self.index()
        items = []
        for key,(home,profile,campaign,label) in entries.items():
            try:
                info = self.run(profile,campaign,'dry','0','summary',{},home=home)
            except (OSError, ValueError, TypeError, KeyError, sqlite3.Error):
                warnings.append(f'{label}: cannot read {profile}/{campaign}. Check access and the matching registry.')
                continue
            items.append(dict(id=key,profile=profile,campaign=campaign,source=label,**info))
        items.sort(key=lambda item:(item['profile'],item['campaign'],item['source']))
        for (p,c),n in Counter((i['profile'],i['campaign']) for i in items).items():
            if n>1:
                warnings.append(f'{p}/{c} exists in multiple stores. Check source and record counts before selecting.')
        return dict(items=items,warnings=warnings,selected_id=self.selected)

    def execute(self,action,data):
        if not isinstance(data,dict):
            raise ValueError('Object required')
        if action=='workspace':
            return self.listing()
        payload = data.copy()
        home,p,c = self.resolve(payload.pop('workspace_id',None))
        read = action in ('dashboard','leads','campaigns')
        result = self.run(p,c,'dry' if read else 'live','0',action,payload,home=home)
        if action=='dashboard':
            result['campaigns'] = [] if p=='music' else self.run(p,c,'dry','0','campaigns',{},home=home)
        elif action=='create_campaign':
            result['workspace_id'] = identifier(home,p,result['campaign'])
        return result
