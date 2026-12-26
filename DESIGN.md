# Sales Pipeline dashboard

The approved mockup, `docs/superpowers/specs/2026-12-26-dashboard-mockup.html`, sets the layout, colours,
wording and behaviour. The dashboard is plain HTML, CSS and JavaScript in `web/`, built into the program.

## Look

- Light and calm. Ground `#f6f2f5`, white cards, ink `#24131d`, soft text `#6b5562`, lines `#e4dae0`.
- Berry `#5a1438` for the Today rail, primary buttons, links and the current page. Rose `#f3c9d8` on berry.
- Butter `#fff3cd` marks the dated fact, in the side panel and inside the message.
- Sea `#0f6a63` for replies, a good fit and "agent listening". Rust `#9a3412` for warnings.
- Schibsted Grotesk, embedded (licence in `web/OFL.txt`). Rounded corners, soft shadows, plain words.

## Pages

| Page | Profiles | Content |
|---|---|---|
| Today | all | Replies, then follow-ups, then everyone who is ready for a first message, with why now, why this person, our guess, about them and history |
| Plan | agency | What will happen, one budget to approve, progress step by step, money for each campaign and what happened |
| Pipeline | all | Board by status, with drag and a status menu on every card |
| Campaigns | agency | Each campaign, its counts, what people said, suggested campaigns and Opportunities |
| Contacts | agency | Everyone ever found, with search, filters and Excel export |
| Releases, Places, Market | later stages | Not built yet |

The top bar has the profile, the week's counts and whether an agent is listening, working or away.
Selecting a name on the board or in Contacts opens the person in a side panel.

## Behaviour

- There is no send button. Copy includes the lines the country requires. Country checks are shown, not copied.
- The country guidance says it is not legal advice.
- Today moves to the next person after a message is sent, snoozed or skipped, and offers Undo. The person on
  screen stays there after copying, saving or asking Claude, and when the list changes by itself.
  Keys: J and K move, C copies, S marks sent, H snoozes, X skips.
- A plan or budget is approved here or in a terminal, never by an agent.
- A first-time user can tell what is happening, what comes next and what it costs. Empty sections are left out.
- Agent changes appear without a reload.
- Works with a keyboard, a screen reader, reduced motion and at phone width. Loads nothing from the internet.
- Stored text is always escaped.
