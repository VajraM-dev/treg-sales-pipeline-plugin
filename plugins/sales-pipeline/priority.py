"""Read-time prioritization. Never change a saved workflow stage or approve outreach."""
from datetime import date

ORDER = {"hot":0, "warm":1, "cold":2, "blocked":3}


def rank(item):
    return ORDER[item["temperature"]], -item["priority_score"], item["domain"]


def recent(day, today, days=90):
    try:
        return 0 <= (today-date.fromisoformat(day)).days <= days
    except (TypeError, ValueError):
        return False


def result(level, score, why, action):
    return dict(temperature=level, priority_score=round(score, 1),
                priority_reason=why, priority_action=action)


def sales(ctx, r):
    status = r.get("status")
    if (r.get("guard") != "clear" or r.get("suppression") or r.get("disqualifiers")
            or status in {"handed off","blocked","won","lost","closed","review required"}
            or r.get("reply") in {"opt-out","bounce","wrong person","no","not interested"}
            or (status == "archived" and r.get("archive_reason") != "Score below 50")):
        return result("blocked",0,"Excluded, closed or restricted.","Keep out of prospecting.")
    evidence = r.get("scores") or {}
    fit = evidence.get("fit",0)
    role = evidence.get("role",0)
    offer = evidence.get("offer",0)
    fresh = recent(r.get("signal_date"),ctx.today)
    activity = evidence.get("activity",0) if fresh else 0
    problem = evidence.get("problem",0) if fresh else 0
    people = [p for p in [r,*r.get("contacts",[])] if p.get("contact") and p.get("role")
              and p.get("source_url") and ctx.check(r["domain"],p.get("email") or "")=="clear"]
    verified = any(p.get("email") and p.get("verification")=="valid"
                   and recent(p.get("verified_date"),ctx.today) for p in people)
    # Preserve the original evidence breakdown. Count people once per account.
    score = (fit + role/2 + offer/3 + activity*.8 + problem
             + 10*bool(people) + 10*verified)
    if (status in {"discovery held","opportunity","proposal"}
            or (status=="replied" and r.get("reply")=="interested")):
        return result("hot",score,"Active buyer conversation.",r.get("next_action") or "Review the conversation.")
    if not fit:
        return result("cold",score,"Target fit is unconfirmed.","Verify the buying team and market first.")
    if status=="later" or r.get("reply") in {"later","out of office"}:
        return result("warm",score,"A follow-up is deferred.","Wait for the agreed return date.")
    if not people:
        action = "Find a named decision-maker for this function."
    elif not verified:
        action = "Verify the buyer's current role and business email."
    elif not problem:
        action = "Check for a current operational need or buying project."
    else:
        action = "Review fit, timing and the evidence for qualification."
    if score >= 60 and offer and problem >= 10 and (problem == 20 or activity >= 12.5):
        return result("hot",score,"Recent evidence of a need and strong account fit.",action)
    if (score >= 30 and (problem or activity or (people and role and offer)
                         or (fit==30 and role and offer))):
        why = ("Named contact with a verified address." if verified else
               "Named contact, work email unverified." if people else "Fit or relevant activity documented.")
        return result("warm",score,why + " Buying intent needs review.",action)
    return result("cold",score,"Limited evidence of current demand.",action)


def can_qualify(ctx, row, assessment):
    if assessment["temperature"] == "blocked" or row.get("suppression") or row.get("disqualifiers"):
        return False
    if row["status"] == "researched" and (row.get("score") or 0) >= 70:
        return True
    # A named, reachable decision maker can make a documented need worth review
    # even when no public rollout announcement exists.
    if row["status"] != "monitor" or assessment["temperature"] != "hot":
        return False
    return row["scores"]["role"] == 10 and any(
        p.get("contact") and p.get("role") and p.get("source_url") and p.get("email")
        and p.get("verification") == "valid" and recent(p.get("verified_date"),ctx.today)
        and ctx.check(row["domain"],p["email"]) == "clear"
        for p in row.get("contacts",[]))


def music(today, outlet, guard, status):
    scores = outlet.get("scores",{})
    fresh = recent(outlet.get("evidence_date"),today)
    score = outlet.get("score",0) - (0 if fresh else scores.get("activity",0))
    if (guard!="clear" or outlet.get("suppression") or outlet.get("rights_conflict")
            or outlet.get("disqualifiers") or status in {"blocked","opted_out"}):
        return result("blocked",0,"Rights, exclusions or relationship restrictions.","Do not pitch.")
    if not scores.get("fit") or score < 50:
        return result("cold",score,"Weak genre, audience or format match.","Look for comparable releases and their editors.")
    route = (outlet.get("submission_open") and outlet.get("submission_route")
             and (not outlet.get("deadline") or outlet["deadline"]>=today.isoformat()))
    if not route:
        return result("warm",score,"Relevant outlet without a confirmed open route.",
                      "Hold. Check official submission terms before pitching.")
    if score >= 70 and fresh and scores.get("activity") and scores.get("access")==10 and outlet.get("eligible"):
        return result("hot",score,"Strong fit, recent coverage and confirmed access.",
                      "Review the track and rights against submission terms.")
    return result("warm",score,"Potential match. Coverage or access needs review.",
                  "Confirm recent coverage and acceptance of this release format.")
