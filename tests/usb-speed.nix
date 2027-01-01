# What the kernel really logs about USB devices at 12 Mbit/s, for the USB checks of the doctor.
{ pkgs, doctor }:
let
  look = pkgs.writeText "look.py" ''
    import json, sys
    from glob import glob
    from importlib.machinery import SourceFileLoader

    doctor = SourceFileLoader("doctor", "${doctor}").load_module()
    devices = [doctor.UsbDevice(path) for path in glob("/sys/bus/usb/devices/[0-9]*-*") if ":" not in path]
    json.dump({device.port.partition("-")[2]: [device.speed, device.could_be_faster] for device in devices}, sys.stdout)
  '';
in
{
  name = "osu-perf-usb-speed";
  nodes.machine = {
    virtualisation.qemu.options = [
      "-audiodev none,id=sound"
      "-device qemu-xhci,id=usb"
      "-device usb-tablet,bus=usb.0,port=1"
      # This hub only supports 12 Mbit/s, so the tablet behind it is slower than it could be.
      "-device usb-hub,bus=usb.0,port=2"
      "-device usb-tablet,bus=usb.0,port=2.1"
      "-device usb-audio,audiodev=sound,bus=usb.0,port=3"
      # USB 2.0, but it supports only 12 Mbit/s.
      "-device usb-mouse,usb_version=1,bus=usb.0,port=4"
    ];
    users.users.admin = {
      isNormalUser = true;
      extraGroups = [ "wheel" ];
    };
    users.users.other.isNormalUser = true;
    environment.systemPackages = [ pkgs.python3 ];
  };
  testScript = ''
    import json

    machine.wait_for_unit("multi-user.target")
    machine.wait_until_succeeds("grep -q USB-Audio /proc/asound/cards")
    print(machine.succeed("journalctl -k -b -o cat --grep '-speed USB device|top speed'"))

    def look(user):
        found = json.loads(machine.succeed(f"su {user} -c 'python3 -B ${look}'"))
        print(user, found)
        assert found["1"][0] == "480", found
        assert all(found[port][0] == "12" for port in ("2.1", "3", "4")), found
        return [found[port][1] for port in ("2.1", "3", "4")]

    with subtest("a user who can read the kernel log"):
        assert look("admin") == [True, False, False]

    with subtest("a user who cannot"):
        # The sound card reports a USB version below 2, so it needs no log.
        assert look("other") == [None, False, None]
  '';
}
