"""Pure profile configuration validation and setup readiness checks."""
import copy
import json
from pathlib import Path
from datetime import date
import re
from urllib.parse import urlsplit

FIELD_ORDER = (
    "allowed_artists",
    'owner', 'sender', 'signature', 'calendar', 'offer', 'target',
    'buyers', 'signals', 'exclusions', 'good_fit', 'poor_fit', 'samples',
    'holidays', 'proof', 'proof_sources', 'tone', 'pricing', 'proposal',
)
TEXT_FIELDS = {
    'owner', 'sender', 'signature', 'calendar', 'offer', 'target',
    'tone', 'pricing', 'proposal',
}
LIST_FIELDS = {
    "allowed_artists",
    'buyers', 'signals', 'exclusions', 'good_fit', 'poor_fit', 'samples',
    'holidays', 'proof',
}
OPTIONAL_TEXT = {'tone', 'pricing', 'proposal'}
MINIMUM_THREE = {'good_fit', 'poor_fit', 'samples'}
METADATA = {'profile', 'campaign', 'registry_id', 'budget_usd', 'unapproved_asset'}
SETUP_FIELDS = (
    'owner', 'sender', 'signature', 'calendar', 'offer', 'target',
    'buyers', 'signals', 'exclusions', 'good_fit', 'poor_fit', 'samples',
    'holidays', 'proof', 'proof_sources',
)
DEFAULT_SAMPLES = {
    sample for path in (Path(__file__).parent/'templates').glob('*.json')
    for sample in json.loads(path.read_text(encoding='utf-8-sig'))['samples']
}
ISO_DATE = re.compile(r'\d{4}-\d{2}-\d{2}')


def _text(value, field, allow_empty=False):
    if type(value) is not str:
        raise ValueError(f'invalid {field}: text required')
    if not value.isprintable():
        raise ValueError(f'invalid {field}: use printable text')
    text = value.strip()
    if not text and not allow_empty:
        raise ValueError(f'invalid {field}: text required')
    return text


def _exact_text(value, field):
    if type(value) is not str:
        raise ValueError(f'invalid {field}: text required')
    if not value or not value.isprintable() or value != value.strip():
        raise ValueError(f'invalid {field}: exact non-empty text required')
    return value


def _text_list(value, field, minimum=0, dates=False):
    if type(value) is not list:
        raise ValueError(f'invalid {field}: list required')
    if len(value) < minimum:
        raise ValueError(f'invalid {field}: at least {minimum} items required')
    items = []
    for item in value:
        if dates:
            if type(item) is not str or not ISO_DATE.fullmatch(item):
                raise ValueError(f'invalid {field}: ISO dates required')
            try:
                day = date.fromisoformat(item)
            except ValueError as exc:
                raise ValueError(f'invalid {field}: ISO dates required') from exc
            if day.isoformat() != item:
                raise ValueError(f'invalid {field}: ISO dates required')
            items.append(item)
        elif field == 'proof':
            items.append(_exact_text(item, field))
        else:
            items.append(_text(item, field))
    if field == 'proof' and len(set(items)) != len(items):
        raise ValueError('invalid proof: duplicate claims')
    return items


def _safe_url(value, field, https_only=True):
    if type(value) is not str:
        raise ValueError(f'invalid {field}: URL required')
    if not value or not value.isprintable() or any(ch.isspace() for ch in value) or '\\' in value:
        raise ValueError(f'invalid {field}: safe URL required')
    try:
        parsed = urlsplit(value)
        parsed.port
    except ValueError as exc:
        raise ValueError(f'invalid {field}: safe URL required') from exc
    schemes = {'https'} if https_only else {'http', 'https'}
    if (parsed.scheme not in schemes or not parsed.hostname
            or parsed.username is not None or parsed.password is not None
            or '@' in parsed.netloc):
        raise ValueError(f'invalid {field}: safe URL required')
    return value


def _proof_sources(value):
    if type(value) is not dict:
        raise ValueError('invalid proof_sources: object required')
    sources = {}
    for claim, link in value.items():
        key = _exact_text(claim, 'proof_sources')
        sources[key] = _safe_url(link, 'proof_sources', https_only=True)
    return sources


def configure(config, data):
    """Validate supplied fields and return a merged copy without performing IO."""
    if type(config) is not dict or type(data) is not dict:
        raise ValueError('configuration and changes must be objects')
    if ("proof" in data) != ("proof_sources" in data):
        raise ValueError("Submit proof and proof_sources together")
    if "allowed_artists" in data and config.get("profile") != "music":
        raise ValueError("Set the artist roster on the music profile only")
    updated = copy.deepcopy(config)
    for key, value in data.items():
        if type(key) is not str or key not in FIELD_ORDER:
            if key in METADATA:
                raise ValueError(f'cannot edit metadata field: {key}')
            raise ValueError(f'unknown configuration field: {key}')
        if key in TEXT_FIELDS:
            if key == 'calendar':
                updated[key] = _safe_url(value, key, https_only=True)
            else:
                updated[key] = _text(value, key, allow_empty=key in OPTIONAL_TEXT)
        elif key in LIST_FIELDS:
            minimum = 3 if key in MINIMUM_THREE else 0
            updated[key] = _text_list(value, key, minimum=minimum, dates=key == 'holidays')
        else:
            updated[key] = _proof_sources(value)
    if 'proof' in data or 'proof_sources' in data:
        proof = updated.get('proof', [])
        sources = updated.get('proof_sources', {})
        if type(proof) is not list or not all(type(claim) is str and claim for claim in proof):
            raise ValueError('invalid proof')
        if type(sources) is not dict or not all(
                type(claim) is str and type(link) is str for claim, link in sources.items()):
            raise ValueError('invalid proof_sources')
        if len(set(proof)) != len(proof) or set(proof) != set(sources):
            raise ValueError('proof and proof_sources must match')
    return updated


def readiness(config):
    """Report setup fields that still need real configuration."""
    if type(config) is not dict:
        raise ValueError('configuration object required')
    missing = []

    def flag(field):
        if field not in missing:
            missing.append(field)

    if config.get("profile") == "music" and not config.get("allowed_artists"):
        flag("allowed_artists")
    proof_claims = None
    for field in SETUP_FIELDS:
        if config.get("profile")=="music" and field in {"proof","proof_sources","calendar"}:
            continue
        value = config.get(field)
        if field in {'owner', 'sender', 'signature', 'offer', 'target'}:
            try:
                _text(value, field)
            except ValueError:
                flag(field)
        elif field == 'calendar':
            try:
                _safe_url(value, field, https_only=True)
            except ValueError:
                flag(field)
        elif field in {'buyers', 'signals', 'exclusions'}:
            try:
                if not _text_list(value, field):
                    flag(field)
            except ValueError:
                flag(field)
        elif field in {'good_fit', 'poor_fit'}:
            try:
                _text_list(value, field, minimum=3)
            except ValueError:
                flag(field)
        elif field == 'samples':
            try:
                samples = _text_list(value, field, minimum=3)
                if any(sample in DEFAULT_SAMPLES for sample in samples):
                    flag(field)
            except ValueError:
                flag(field)
        elif field == 'holidays':
            try:
                _text_list(value, field, dates=True)
            except ValueError:
                flag(field)
        elif field == 'proof':
            try:
                claims = _text_list(value, field)
                if claims:
                    proof_claims = claims
                else:
                    flag(field)
            except ValueError:
                flag(field)
        elif field == 'proof_sources' and proof_claims is not None:
            try:
                sources = _proof_sources(value)
                if set(sources) != set(proof_claims):
                    flag(field)
            except ValueError:
                flag(field)
    return {'missing': missing, 'ready': not missing}
