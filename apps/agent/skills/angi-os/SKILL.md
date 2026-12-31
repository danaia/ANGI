---
name: angi-os
description: What ANGI is, how to use it, and how to change it. Look up ANGI facts (settings, shortcuts, commands, apps, services, paths, source, updates) in a compact manifest before answering or acting.
---

# Know ANGI

ANGI is not Debian, Arch or any other distribution, so do not answer from general Linux habits. Its facts
are in `manifest.json` beside this file: `about` describes the system and `topics` holds one topic per line.

## Look something up

Read only the lines you need. Each has `id`, `title`, `ask` (search words), `text` (the facts) and `see`
(the source document, relative to the ANGI checkout):

```sh
grep -i 'bluetooth' /usr/share/agx/agent/skills/angi-os/manifest.json
grep -o '"id": "[^"]*", "title": "[^"]*"' /usr/share/agx/agent/skills/angi-os/manifest.json   # every topic
```

Open the `see` document in `/var/lib/agx-data/angi-dev` when the topic is not detailed enough.

## Answer

- State what the topic says. If no topic or document covers it, say so; never invent an ANGI command, menu,
  setting, path or shortcut.
- Give the simplest route first: a setting, then a command, then a change to ANGI's source.
- Check live state with a read-only command (`agx status`, `agx services`, `angi-update status`) when the
  answer depends on this device, and say what you checked.
- Warn before anything that erases data, restarts the computer, closes sessions or opens network access.

## Change

Start with the `make-changes` topic, then read the skill for the part you are changing:

| Change | Skill |
| --- | --- |
| Choosing the smallest build and deployment | `angi-system-changes` |
| Desktop code | `angi-gui` and `angi-design` |
| Services, packages, commands, administrator work | `angi-development` |

## Keep it true

When a change alters something a topic states, update that topic in
`apps/agent/skills/angi-os/manifest.json` in the same change. Keep one topic per line and under 900
characters, put the words people would actually ask with in `ask`, and add a question to
`crates/agx-gui/src/local_chat/guide_questions.json`. Local Chat compiles the manifest into the desktop, so
it updates with the next desktop release.
