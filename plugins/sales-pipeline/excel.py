"""One local, formula-free Excel sheet for a campaign's leads."""
import io
import re
import zipfile
from xml.sax.saxutils import escape

MIME = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
MAIN = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main'
REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
HEADERS = ('Company', 'Contact', 'Role', 'CRM email', 'CRM verification', 'Research email',
           'Provider check', 'Provider check date', 'Stage', 'Temperature', 'Priority', 'Priority if confirmed',
           'Evidence score', 'Fit', 'Activity', 'Problem', 'Offer', 'Role score', 'Next action',
           'Contact source', 'Fact', 'Evidence source', 'Signal date', 'Hypothesis', 'Archive reason', 'CRM check date')


def rows(board):
    for account in board['accounts']:
        people = list(account.get('contacts', []))
        if account.get('contact') or account.get('email'):
            primary = next((p for p in people if account.get('email') == p.get('email')
                            and account.get('email')), None)
            if primary is None:
                people.insert(0, account)
            else:
                people[people.index(primary)] = primary | {k: account[k] for k in
                    ('contact','role','verification','verified_date') if account.get(k)}
        scores = account.get('scores') or {}
        for person in people or [{}]:
            preview = person.get('research_email', {})
            yield (account['domain'], person.get('contact'), person.get('role'), person.get('email'),
                   person.get('verification'), preview.get('email'), preview.get('status'),
                   preview.get('day'), account.get('status'), account.get('temperature'),
                   account.get('priority_score'), account.get('priority_if_confirmed'), account.get('score'),
                   *(scores.get(k) for k in ('fit','activity','problem','offer','role')),
                   account.get('next_action') or account.get('priority_action'), person.get('source_url'),
                   account.get('fact'), account.get('source_url'), account.get('signal_date'),
                   account.get('hypothesis'), account.get('archive_reason'), person.get('verified_date'))


def cell(value, header=False):
    if type(value) in (int, float):
        return f'<c><v>{value}</v></c>'
    text = '' if value is None else str(value)
    text = re.sub(r'[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff]', '', text)
    if len(text) > 32767:
        raise ValueError('A lead field exceeds the Excel cell limit of 32,767 characters.')
    # Inline strings keep imported text literal even when it starts with "=".
    return f'<c t="inlineStr" s="{int(header)}"><is><t xml:space="preserve">{escape(text)}</t></is></c>'


def workbook(board):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w', zipfile.ZIP_DEFLATED) as book:
        book.writestr('[Content_Types].xml', """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
          <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
          <Default Extension="xml" ContentType="application/xml"/>
          <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
          <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
          <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
        </Types>""")
        for path, targets in [('_rels/.rels', [('officeDocument','xl/workbook.xml')]),
                              ('xl/_rels/workbook.xml.rels', [('worksheet','worksheets/sheet1.xml'),('styles','styles.xml')])]:
            links = ''.join(f'<Relationship Id="r{i}" Type="{REL}/{kind}" Target="{target}"/>'
                            for i,(kind,target) in enumerate(targets))
            book.writestr(path, f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{links}</Relationships>')
        book.writestr('xl/workbook.xml', f'<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Leads" sheetId="1" r:id="r0"/></sheets></workbook>')
        book.writestr('xl/styles.xml', f"""<styleSheet xmlns="{MAIN}">
          <fonts count="2"><font><sz val="10"/><name val="Calibri"/></font><font><b/><color rgb="FFFFFFFF"/><sz val="10"/><name val="Calibri"/></font></fonts>
          <fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF164859"/></patternFill></fill></fills>
          <borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
          <cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFill="1" applyFont="1"/></cellXfs>
          <cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>""")
        widths = (29,30,44,42,22,42,24,25,20,18,15,26,20,12,14,14,12,16,54,48,70,48,18,62,32,22)
        cols = ''.join(f'<col min="{i}" max="{i}" width="{width}" customWidth="1"/>' for i,width in enumerate(widths,1))
        with book.open('xl/worksheets/sheet1.xml','w') as sheet:
            sheet.write(f'<worksheet xmlns="{MAIN}"><sheetViews><sheetView workbookViewId="0"><pane xSplit="2" ySplit="1" topLeftCell="C2" activePane="bottomRight" state="frozen"/></sheetView></sheetViews><cols>{cols}</cols><sheetData>'.encode())
            sheet.write(('<row>'+''.join(cell(h,True) for h in HEADERS)+'</row>').encode())
            count = 1
            for row in rows(board):
                count += 1
                sheet.write(('<row>'+''.join(map(cell,row))+'</row>').encode())
            sheet.write(f'</sheetData><autoFilter ref="A1:Z{count}"/></worksheet>'.encode())
    return buf.getvalue()
