CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
CREATE TABLE salts(id INTEGER PRIMARY KEY, value BLOB NOT NULL) STRICT;
CREATE TABLE suppressions(key_hash TEXT PRIMARY KEY, salt_id INTEGER NOT NULL REFERENCES salts(id),
  kind TEXT NOT NULL CHECK(kind IN ('optout','bounce')), at TEXT NOT NULL) STRICT;
CREATE TABLE profiles(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK(kind IN ('agency','label')), sender_name TEXT NOT NULL DEFAULT '',
  signature TEXT NOT NULL DEFAULT '', postal_address TEXT NOT NULL DEFAULT '',
  weekly_target INTEGER NOT NULL DEFAULT 20 CHECK(weekly_target BETWEEN 1 AND 500),
  calendar_url TEXT, is_current INTEGER NOT NULL DEFAULT 0) STRICT;
CREATE TABLE campaigns(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  kind TEXT NOT NULL CHECK(kind IN ('bet','release')), title TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('suggested','running','stopped')),
  segment TEXT NOT NULL DEFAULT '', problem TEXT NOT NULL DEFAULT '', buyer TEXT NOT NULL DEFAULT '',
  offer TEXT NOT NULL DEFAULT '', proof TEXT NOT NULL DEFAULT '', countries TEXT NOT NULL DEFAULT '[]',
  evidence TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, UNIQUE(profile_id,title)) STRICT;
CREATE TABLE opportunities(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  text TEXT NOT NULL, url TEXT NOT NULL, dated_on TEXT NOT NULL) STRICT;
CREATE TABLE companies(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  name TEXT NOT NULL, domain TEXT, industry TEXT NOT NULL DEFAULT '', size TEXT NOT NULL DEFAULT '',
  city TEXT NOT NULL DEFAULT '', country TEXT NOT NULL DEFAULT '', UNIQUE(profile_id,domain)) STRICT;
CREATE TABLE campaign_companies(campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
  company_id INTEGER NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
  fit TEXT CHECK(fit IN ('yes','no')), fit_reason TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(campaign_id,company_id)) STRICT;
CREATE TABLE signals(id INTEGER PRIMARY KEY, company_id INTEGER NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
  fact TEXT NOT NULL, label TEXT NOT NULL, url TEXT NOT NULL, dated_on TEXT NOT NULL, checked_on TEXT NOT NULL,
  UNIQUE(company_id,url,fact)) STRICT;
CREATE TABLE people(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  company_id INTEGER REFERENCES companies(id), name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
  city TEXT NOT NULL DEFAULT '', country TEXT NOT NULL DEFAULT '', source_label TEXT NOT NULL,
  source_url TEXT NOT NULL, found_on TEXT NOT NULL) STRICT;
CREATE TABLE routes(id INTEGER PRIMARY KEY, person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('email','form','profile')), value TEXT NOT NULL,
  result TEXT NOT NULL DEFAULT 'unchecked'
    CHECK(result IN ('valid','invalid','catch_all','risky','unknown','unchecked')),
  checked_on TEXT, consent_source TEXT, consent_on TEXT, UNIQUE(person_id,kind,value)) STRICT;
CREATE TABLE leads(id INTEGER PRIMARY KEY, campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
  person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
  status TEXT NOT NULL CHECK(status IN ('not_ready','ready','waiting','replied','meeting','snoozed','closed')),
  status_since TEXT NOT NULL, fit TEXT NOT NULL CHECK(fit IN ('yes','maybe','no')), fit_reason TEXT NOT NULL,
  why_person TEXT NOT NULL DEFAULT '', guess TEXT NOT NULL DEFAULT '', next_step TEXT NOT NULL DEFAULT '',
  due_on TEXT, skip_until TEXT, snoozed_from TEXT, sent_count INTEGER NOT NULL DEFAULT 0,
  close_reason TEXT, deal_minor INTEGER, deal_currency TEXT, UNIQUE(campaign_id,person_id)) STRICT;
CREATE TABLE messages(id INTEGER PRIMARY KEY, lead_id INTEGER NOT NULL REFERENCES leads(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('first','followup','answer')), body TEXT NOT NULL,
  fact_text TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, sent_at TEXT, sent_body TEXT,
  subject TEXT NOT NULL DEFAULT '') STRICT;
CREATE UNIQUE INDEX one_draft ON messages(lead_id) WHERE sent_at IS NULL;
CREATE TABLE events(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  person_id INTEGER REFERENCES people(id) ON DELETE CASCADE, lead_id INTEGER REFERENCES leads(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', at TEXT NOT NULL, before_json TEXT,
  undone INTEGER NOT NULL DEFAULT 0) STRICT;
CREATE TABLE budgets(id INTEGER PRIMARY KEY, campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
  limit_micro INTEGER NOT NULL CHECK(limit_micro > 0), approved_via TEXT NOT NULL, approved_at TEXT NOT NULL) STRICT;
CREATE TABLE lookups(id INTEGER PRIMARY KEY, campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
  recipe TEXT NOT NULL, step TEXT NOT NULL, endpoint TEXT NOT NULL, idem_key TEXT NOT NULL UNIQUE,
  request_json TEXT NOT NULL, cap_micro INTEGER NOT NULL, charged_micro INTEGER,
  state TEXT NOT NULL CHECK(state IN ('pending','done','empty','failed','held')), call_id TEXT,
  company_id INTEGER REFERENCES companies(id), person_id INTEGER REFERENCES people(id) ON DELETE SET NULL,
  result_json TEXT, at TEXT NOT NULL) STRICT;
CREATE TABLE requests(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  action TEXT NOT NULL CHECK(action IN ('write','shorten','another_angle','find_more','refresh','custom')),
  person_id INTEGER REFERENCES people(id) ON DELETE CASCADE, campaign_id INTEGER REFERENCES campaigns(id),
  text TEXT NOT NULL DEFAULT '' CHECK(length(text) <= 300),
  state TEXT NOT NULL CHECK(state IN ('waiting','working','done','failed')), result TEXT,
  created_at TEXT NOT NULL, claimed_at TEXT, finished_at TEXT) STRICT;
CREATE TABLE plans(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  state TEXT NOT NULL CHECK(state IN ('draft','approved','finished','stopped')),
  suggested_micro INTEGER NOT NULL CHECK(suggested_micro > 0), limit_micro INTEGER,
  steps TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL,
  approved_via TEXT, approved_at TEXT, ended_at TEXT) STRICT;
CREATE UNIQUE INDEX one_open_plan ON plans(profile_id) WHERE state IN ('draft','approved');
CREATE TABLE plan_campaigns(plan_id INTEGER NOT NULL REFERENCES plans(id),
  campaign_id INTEGER NOT NULL REFERENCES campaigns(id), spent_before_micro INTEGER NOT NULL DEFAULT 0,
  allocated_micro INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(plan_id,campaign_id)) STRICT;
CREATE TABLE plan_log(id INTEGER PRIMARY KEY, plan_id INTEGER NOT NULL REFERENCES plans(id),
  campaign_id INTEGER REFERENCES campaigns(id), text TEXT NOT NULL, at TEXT NOT NULL) STRICT;
CREATE INDEX people_company ON people(company_id);
CREATE INDEX routes_email ON routes(lower(value)) WHERE kind = 'email';
CREATE INDEX leads_person ON leads(person_id);
CREATE INDEX messages_lead ON messages(lead_id);
CREATE INDEX events_person ON events(person_id);
CREATE INDEX events_lead ON events(lead_id);
CREATE INDEX events_kind ON events(kind, at);
