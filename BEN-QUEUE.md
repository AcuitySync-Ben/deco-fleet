# BEN-QUEUE

Open items for Ben, newest first. Each has a proposed default.

## 2026-12-03 — after the third two-computer test

1. **Run the two-computer test once more, on the new download.** Same as
   last time: desktop hosts, laptop joins, laptop left exactly as it was.
   Paste both windows. You have the right download if the progress lines
   contain the words "plain link". If Windows asks about network access
   again, click Allow. This run tells me whether the stalls are your
   home network or the program.

2. **Is the desktop on a network cable or on Wi-Fi?** One word. It
   changes how I read the result.

3. **The test program now opens a second, tiny connection** between the
   computers in a match, for measuring only: about twenty small packets
   a second each way between the host and each other computer, and it
   listens only to computers in the match. It is already in the new
   download, because the next test needs it. Default: keep it through
   Phase 0, then remove it or keep it as a diagnostic. Say so if you
   want it out sooner. It needs nothing from you at home. With a friend
   on another network it will just print "n/a" unless UDP port 47802 is
   forwarded along with 47800; the match itself does not need it.

## 2026-12-03 — after the first two-computer test

1. **Your router did not open a port (no UPnP).** For a friend on another
   network, pick one. Default: (a).
   (a) The friend hosts and you join. Works if their router has UPnP on,
       which many do. Costs you nothing; try this first.
   (b) Turn on UPnP in your router's settings.
   (c) Forward UDP port 47800 to your desktop in your router's settings.

## 2026-12-03 — after the move to 3D

2. **Write the reason ships have a top speed.** Yours: it is lore.
   Placeholder in DESIGN.md: `[[BEN: in-world reason ships have a top
   speed]]`.

3. **Roll.** Hulls currently stay keel-down: they turn and pitch but do
   not roll. Default: add roll, with separate upper and lower firing
   arcs, when the real ship rules are written in Phase 1.

4. **How tall is a battle?** Placeholder: 8,000 wide, 2,000 tall, so
   height matters but fleets still meet. Default: keep until there is a
   view to judge it in.

5. **3D orders are the hard design problem now.** Telling a ship where to
   go in three dimensions from a flat screen is the part this genre gets
   wrong most often. It is a Phase 1 job (camera and order interface) and
   it is yours to judge by feel. Default: I prototype two or three order
   schemes in the gray-box view and you pick.

## 2026-12-02 — after Phase 0, part two

2. **Then the same with one friend on another network.** This is the
   first real internet test. If they cannot join, the note the host
   prints says why (usually the router did not open the port). Send me
   what both screens say.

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

## Resolved

Numbers above keep the ones they were given; gaps are items that moved
here.

- 2026-12-03: two-computer test run three times (first: laptop slept;
  36c08bc: in sync with stalls; 41827eb: contact lost at 271 s).
- 2026-12-03: the Claude GitHub App is installed; Fable pushes.
- 2026-12-03: benchmark on the Ryzen 5 2600 done (0.29 ms per tick for
  300 ships, against a 5 ms budget).
- 2026-12-02: pushed to GitHub; Windows and Linux agree on every hash.
- License file: still your call, no change. Default remains GPL-3.0 for
  code when you confirm.
