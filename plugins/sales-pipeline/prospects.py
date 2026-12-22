"""Sourced business contacts on an existing account.

Recording contacts never advances outreach, approves a draft or replaces the
account's existing primary contact. The caller owns the transaction and the
profile boundary.
"""
import copy
from urllib.parse import urlsplit

import workflow


ALLOWED_STATUSES = {"monitor", "researched", "qualified"}
CONTACT_FIELDS = {"contact", "role", "source_url", "email"}
VERIFICATION_FIELDS = {"verification", "confirmed", "verified_date", "verification_source"}
ALLOWED_CONTACT_FIELDS = CONTACT_FIELDS | VERIFICATION_FIELDS


def eligible(ctx, record):
    """Require an account that may receive enrichment contacts."""
    workflow.require(isinstance(record, dict), "record required")
    domain = workflow.normalize_domain(record.get("domain"))
    if record.get("suppression"):
        raise ValueError("blocked: suppressed account")
    workflow.check(ctx, domain)
    status = record.get("status")
    if status in ALLOWED_STATUSES:
        return record
    if status == "archived":
        scores = record.get("scores")
        fit = scores.get("fit") if isinstance(scores, dict) else None
        disqualifiers = record.get("disqualifiers")
        if (type(fit) in (int, float) and fit >= 15
                and isinstance(disqualifiers, list) and not disqualifiers
                and record.get("archive_reason") == "Score below 50"):
            return record
    raise ValueError("not eligible for enrichment")


def _contact(item, domain, today):
    workflow.require(isinstance(item, dict), "contact object required")
    workflow.require(not (item.keys() - ALLOWED_CONTACT_FIELDS), "unexpected contact fields")
    contact = workflow.field(item, "contact")
    role = workflow.field(item, "role")
    source_url = workflow.url(item, "source_url")
    email = workflow.normalize_email(item["email"], domain) if "email" in item else None
    verification = None
    if "verification" in item:
        workflow.require(email is not None, "verification needs a specific work email")
        verdict = item.get("verification")
        workflow.require(isinstance(verdict, str) and verdict.strip() == "valid",
                         "only valid verification is supported")
        workflow.require(item.get("confirmed") is True, "explicit confirmed:true required")
        verified_date = workflow.field(item, "verified_date")
        workflow.require(verified_date == today, "verified_date must be today")
        verification_source = workflow.url(item, "verification_source")
        workflow.require(urlsplit(verification_source).scheme == "https",
                         "verification_source must use HTTPS")
        verification = dict(verification="valid", verified_date=today,
                            verification_source=verification_source)
    else:
        workflow.require(not ({"confirmed", "verified_date", "verification_source"} & item.keys()),
                         "verification:'valid' required for verification fields")
    return dict(contact=contact, role=role, source_url=source_url,
                email=email, verification=verification)


def _norm_name(value):
    return " ".join(str(value).split()).casefold()


def _norm_email(value):
    return value.strip().lower() if isinstance(value, str) else ""


def _merge(contacts, item, account_contact, account_email):
    name = _norm_name(item["contact"])
    email = item["email"]
    if (email and isinstance(account_email, str)
            and _norm_email(account_email) == email
            and isinstance(account_contact, str)
            and _norm_name(account_contact) != name):
        raise ValueError("email belongs to another person")
    for existing in contacts:
        if (email and _norm_email(existing.get("email")) == email
                and _norm_name(existing.get("contact", "")) != name):
            raise ValueError("email belongs to another person")
    target = next((existing for existing in contacts
                   if _norm_name(existing.get("contact", "")) == name), None)
    if target is None:
        target = dict(contact=item["contact"], role=item["role"], source_url=item["source_url"])
        if email is not None:
            target["email"] = email
        if item["verification"] is not None:
            target.update(item["verification"])
        contacts.append(target)
        return
    target["role"] = item["role"]
    if not target.get("source_url"):
        target["source_url"] = item["source_url"]
    if email is not None:
        workflow.require(not target.get("email") or target["email"] == email,
                         "Different email for this person. Review identity before replacing it.")
        target["email"] = email
    if item["verification"] is not None:
        target.update(item["verification"])


def handle(ctx, action, data):
    workflow.require(action == "prospect", "unknown action")
    workflow.require(isinstance(data, dict), "object required")
    if "contacts" in data:
        workflow.require(data.keys() <= {"domain", "contacts"}, "unexpected fields")
        rows = data.get("contacts")
        workflow.require(isinstance(rows, list) and rows, "contacts required")
    else:
        workflow.require(data.keys() <= ({"domain"} | ALLOWED_CONTACT_FIELDS), "unexpected fields")
        rows = [{key: value for key, value in data.items() if key != "domain"}]
    domain = workflow.normalize_domain(data.get("domain"))
    rec = workflow.account(ctx, domain)
    eligible(ctx, rec)
    today = ctx.today.isoformat()
    incoming = [_contact(row, domain, today) for row in rows]
    for item in incoming:
        workflow.check(ctx, domain, item.get("email") or "")
    existing = rec.get("contacts", [])
    workflow.require(isinstance(existing, list), "invalid contacts")
    workflow.require(all(isinstance(contact, dict) for contact in existing), "invalid contacts")
    contacts = [copy.deepcopy(contact) for contact in existing]
    for item in incoming:
        _merge(contacts, item, rec.get("contact"), rec.get("email"))
    emails = sorted({item["email"] for item in incoming if item.get("email")})
    for email in emails:
        ctx.claim(domain, email)
    if not emails:
        ctx.claim(domain)
    rec["contacts"] = contacts
    return workflow.save(ctx, rec, "prospect")
