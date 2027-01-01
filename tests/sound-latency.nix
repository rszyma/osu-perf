# Measures a virtual cable (snd-aloop), whose delay has to follow the size of the buffer.
{ sound-latency }:
{
  name = "osu-perf-sound-latency";
  nodes.machine = {
    boot.kernelModules = [ "snd-aloop" ];
    virtualisation.qemu.options = [
      "-audiodev none,id=sound"
      "-device qemu-xhci"
      "-device usb-audio,audiodev=sound"
    ];
    environment.systemPackages = [ sound-latency ];
  };
  testScript = ''
    import re

    TOOL = "osu-perf-sound-latency"
    machine.wait_for_unit("multi-user.target")
    print(machine.succeed("cat /proc/asound/cards"))

    def rows(out):
        print(out)
        found = [line.split() for line in out.splitlines() if re.match(r"\d+x\d+ ", line)]
        return {row[0]: [float(x) for x in row[1:4]] + row[4:] for row in found}

    with subtest("the steps in Linux"):
        got = rows(machine.succeed(f"{TOOL} -r 48000 -n 8 -o hw:Loopback,0 480x3 2>&1"))["480x3"]
        assert 0 <= got[0] <= 10.5 and 15 <= got[1] <= 20.5, got

    with subtest("through the cable"):
        out = machine.succeed(f"{TOOL} -r 48000 -n 12 -i Loopback,1 -o Loopback 480x2 480x4 960x4 2>&1")
        got = rows(out)
        total = {name: float(row[4]) for name, row in got.items()}
        rest = {name: float(row[3]) for name, row in got.items()}
        # Two periods more are 20 ms. The timer of the virtual card is not exact.
        assert abs(total["480x4"] - total["480x2"] - 20) < 6, total
        assert abs(total["960x4"] - total["480x4"] - 35) < 10, total
        assert all(-3 < ms < 6 for ms in rest.values()), rest

    with subtest("without a cable it hears nothing"):
        status, out = machine.execute(f"{TOOL} -r 48000 -n 3 -i hw:Loopback,1,1 -o hw:Loopback,0,0 480x3 2>&1")
        assert status == 1 and "heard no click" in out, (status, out)

    with subtest("it ends with a USB card and buffers which are too small"):
        card = machine.succeed("sed -n 's/^ *\\([0-9]*\\) .*USB-Audio.*/\\1/p' /proc/asound/cards").strip()
        for sizes in ("48x2", "48x3 480x3"):
            status, out = machine.execute(f"timeout 40 {TOOL} -r 48000 -n 5 -o {card} {sizes} 2>&1")
            print(out)
            assert status in (0, 1), (status, out)

    with subtest("it tells what the card changed, and measures nothing twice"):
        out = machine.execute(f"timeout 40 {TOOL} -r 96000 -n 2 -o {card} 32x2 16x4 480x3 2>&1")[1]
        print(out)
        assert "does not support 96000 Hz, so it runs at 48000 Hz" in out, out
        assert "32x2: the card makes it 48x2\n" in out and "16x4: the card makes it 48x2, see above\n" in out, out
        assert out.count("48x2: no click") <= 1 and "480x3 " in out, out

    with subtest("it finds the best buffer"):
        out = machine.succeed(f"timeout 100 {TOOL} -b -n 3 -o {card} 2>&1")
        print(out)
        best = re.search(r"^Best: (\d+)x(\d+) at 48000 Hz, ([\d.]+) ms without the DAC$", out, re.M)
        assert best and 48 < int(best[1]) * (int(best[2]) - 1) and float(best[3]) < 40, out
        assert "sample rates      48000 Hz" in out and "shortest period   1.000 ms" in out, out
        assert re.search(r"^48000 +2 +[\d ]*\b48\b[\d ]* +[\d ]*\b" + best[1] + r"\b", out, re.M), out

    with subtest("wrong use"):
        status, out = machine.execute(f"{TOOL} -o Loopback 480 2>&1")
        assert status == 2 and "is no buffer" in out, (status, out)
        status, out = machine.execute(f"{TOOL} 2>&1 </dev/null")
        assert status == 2 and "  Loopback " in out, (status, out)

    with subtest("it asks for the cards"):
        out = machine.succeed(f"printf '1\\n\\n' | script -qec '{TOOL} -r 48000 -n 2 480x3' /dev/null")
        print(out)
        assert "Which output?" in out and "480x3" in out, out
        status, out = machine.execute(f"{TOOL} -o 9 480x3 2>&1")
        assert status == 1, (status, out)
  '';
}
