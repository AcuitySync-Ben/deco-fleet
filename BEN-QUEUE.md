# BEN-QUEUE

Open items for Ben, newest first. Each has a proposed default.

## 2026-12-02 — after Phase 0, part two

1. **Run the two-computer test.** (Blocked on you; this is the point of
   part two.) Everything passes between programs on one machine. Nothing
   has crossed a real home router. Download the Windows test build from
   the repo's Releases page (`phase0-test`), unzip it on your desktop and
   your laptop, read `READ-ME-FIRST.txt`. First `2-TEST-ON-THIS-PC`, then
   host on one and join from the other. Send back the RESULT lines.

2. **Then the same with one friend on another network.** This is the
   first real internet test. If they cannot join, the note the host
   prints says why (usually the router did not open the port). Send me
   what both screens say.

3. **Benchmark on the Ryzen.** Still open from part one, now one
   double-click: `1-BENCHMARK` in the same download.

4. **UPnP: keep or remove?** The host asks the home router to open a port
   so people on other networks can join without a relay. It contacts only
   your own router. Default: keep. Without it, hosting from home needs a
   manually forwarded port or a volunteer relay.

5. **Windows will warn about the download.** The programs are unsigned,
   so SmartScreen says "unknown publisher" and the firewall asks about
   network access. Code signing costs money every year. Default: stay
   unsigned through Phase 0 and tell testers to click through.

6. **Do your three friends use Windows?** The download is Windows only.
   Default: Windows only until someone needs Mac or Linux; adding them is
   small.

7. **Repo is public.** DESIGN.md leaves public or private to you and the
   plan said private for now. It is currently public, and the Releases
   download link only works for others while it stays public. Default:
   leave public.

8. **Let Fable push.** Claude has read-only access to the repo, so each
   round still needs you to push. Installing the Claude GitHub App on the
   repo removes that step. Default: install it.

## Resolved

- 2026-12-02: pushed to GitHub; Windows and Linux agree on every hash.
- License file: still your call, no change. Default remains GPL-3.0 for
  code when you confirm.
