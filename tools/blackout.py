#!/usr/bin/env python3
"""Run a 2-machine deco-net match on this computer and cut the link between
the two copies on a schedule, to see how the program reacts to a dead link.
A developer tool: Linux, root and iptables. Not part of the test download.

usage: blackout.py EXE MINUTES SPEC [SPEC...]
  EXE  = path to a built deco-net
  SPEC = START:DURATION[:DIR]   seconds after the match starts, seconds long
         DIR = both (default) | to_join (host->joiner dead) | to_host

  CUT=game in the environment cuts only the game's own port, leaving the
  plain-link probe working: what a stuck transport on a live network looks
  like. The default cuts everything, like a real dead network.

The cut is a packet-drop rule on the loopback interface, so the programs
see silent loss, the same as a radio link that stops delivering. Each
output line is stamped with seconds since the match started; H is the
host, J the joiner.
"""
import os, subprocess, sys, tempfile, threading, time

HOST_PORT, JOIN_PORT = 47800, 47900


def rules(direction):
    # A machine may dial from a port of its own choosing, so each side's
    # listening port identifies both directions: packets to it travel one
    # way, packets from it the other.
    r = []
    to_host = [("--dport", HOST_PORT), ("--sport", JOIN_PORT)]
    to_join = [("--sport", HOST_PORT), ("--dport", JOIN_PORT)]
    # CUT=game leaves the plain-link probe (two ports above the host's game
    # port) working; the default cuts it as well, like a real dead network.
    if os.environ.get("CUT") != "game":
        to_host.append(("--dport", HOST_PORT + 2))
        to_join.append(("--sport", HOST_PORT + 2))
    match = {"both": to_host + to_join, "to_host": to_host, "to_join": to_join}[direction]
    for m, port in match:
        for proto in ("udp", "tcp"):
            r.append(["INPUT", "-i", "lo", "-p", proto, m, str(port), "-j", "DROP"])
    return r


def ipt(flag, rule, must=False):
    done = subprocess.run(["iptables", flag] + rule, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if must and done.returncode != 0:
        # A cut that did not happen must not be reported as one.
        sys.exit("could not set a packet-drop rule (needs root and iptables): " + " ".join(rule))


def main():
    exe, minutes, specs = sys.argv[1], sys.argv[2], sys.argv[3:]
    cuts = []
    for s in specs:
        parts = s.split(":")
        cuts.append((float(parts[0]), float(parts[1]), parts[2] if len(parts) > 2 else "both"))
    for r in rules("both"):
        ipt("-D", r)
    work = tempfile.mkdtemp(prefix="blackout-")
    t0 = [None]
    lock = threading.Lock()

    def stamp():
        return "  --.--" if t0[0] is None else f"{time.monotonic() - t0[0]:7.2f}"

    def pump(name, proc):
        for line in proc.stdout:
            line = line.rstrip("\n")
            with lock:
                if name == "H" and line.startswith("everyone is here"):
                    t0[0] = time.monotonic()
                print(f"{stamp()} {name} {line}", flush=True)

    env = dict(os.environ)
    env.pop("CUT", None)
    host = subprocess.Popen([exe, "host", "--players", "2", "--minutes", minutes, "--port", str(HOST_PORT), "--seed", "1929"],
                            cwd=work, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
    invite = None
    pending = []
    while invite is None:
        line = host.stdout.readline()
        if not line:
            sys.exit("host exited early")
        pending.append(line.rstrip("\n"))
        if line.startswith("INVITE ") and "/127.0.0.1/" in line and "quic" in line:
            invite = line.split()[1]
    for l in pending:
        if not l.startswith("INVITE"):
            print(f"  --.-- H {l}")
    threading.Thread(target=pump, args=("H", host), daemon=True).start()
    joiner = subprocess.Popen([exe, "join", invite, "--port", str(JOIN_PORT)],
                              cwd=work, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
    threading.Thread(target=pump, args=("J", joiner), daemon=True).start()
    while t0[0] is None:
        time.sleep(0.01)
        if host.poll() is not None:
            sys.exit("host exited before the match started")
    try:
        for start, dur, direction in sorted(cuts):
            delay = t0[0] + start - time.monotonic()
            if delay > 0:
                time.sleep(delay)
            for r in rules(direction):
                ipt("-I", r, must=True)
            with lock:
                print(f"{stamp()} * LINK CUT ({direction}) for {dur} s", flush=True)
            time.sleep(dur)
            for r in rules(direction):
                ipt("-D", r)
            with lock:
                print(f"{stamp()} * LINK BACK", flush=True)
        host.wait(timeout=float(minutes) * 60 * 3 + 120)
        joiner.wait(timeout=60)
    finally:
        for r in rules("both"):
            ipt("-D", r)
        for p in (host, joiner):
            if p.poll() is None:
                p.kill()
    time.sleep(0.3)


if __name__ == "__main__":
    main()
