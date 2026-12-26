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
ALTER TABLE campaign_companies ADD COLUMN fit TEXT CHECK(fit IN ('yes','no'));
ALTER TABLE campaign_companies ADD COLUMN fit_reason TEXT NOT NULL DEFAULT '';
ALTER TABLE messages ADD COLUMN subject TEXT NOT NULL DEFAULT '';
-- The history shows these lines, which the program wrote with its old word for a campaign.
UPDATE events SET text = CASE text
    WHEN 'Added to a bet.' THEN 'Added to a campaign.'
    WHEN 'Created a bet.' THEN 'Created a campaign.'
    WHEN 'Changed a bet.' THEN 'Changed a campaign.'
    WHEN 'Bet suggested.' THEN 'Campaign suggested.'
    WHEN 'Bet started.' THEN 'Campaign started.'
    ELSE 'Campaign stopped.' END
  WHERE kind IN ('found','bet') AND text IN ('Added to a bet.','Created a bet.','Changed a bet.',
    'Bet suggested.','Bet started.','Bet stopped.');
