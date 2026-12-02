"""List administratively up tunnel interfaces using Linux route netlink."""
import json
import socket
import struct


HEADER = struct.Struct("=IHHII")
INTERFACE = struct.Struct("=BBHiII")
ATTRIBUTE = struct.Struct("=HH")
VPN_TYPES = {b"tun", b"wireguard", b"xfrm"}


def messages(data, header):
    offset = 0
    while offset + header.size <= len(data):
        length, *fields = header.unpack_from(data, offset)
        if length < header.size or offset + length > len(data):
            raise ValueError("Invalid network link reply.")
        yield fields, data[offset + header.size:offset + length]
        offset += (length + 3) & ~3


def interfaces():
    with socket.socket(socket.AF_NETLINK, socket.SOCK_RAW, socket.NETLINK_ROUTE) as route:
        route.settimeout(2)
        route.bind((0, 0))
        # RTM_GETLINK with NLM_F_REQUEST | NLM_F_DUMP.
        request = INTERFACE.pack(socket.AF_UNSPEC, 0, 0, 0, 0, 0)
        route.send(HEADER.pack(HEADER.size + len(request), 18, 0x301, 1, 0) + request)
        found = set()
        while True:
            packet, sender = route.recvfrom(65536)
            if sender[0] != 0:
                continue
            for (kind, _, sequence, _), payload in messages(packet, HEADER):
                if sequence != 1:
                    continue
                if kind == 3:
                    return sorted(found)
                if kind == 2:
                    raise OSError("Could not read network interfaces.")
                if kind != 16 or not INTERFACE.unpack_from(payload)[4] & 1:
                    continue
                link = {field[0] & 0x3FFF: value
                        for field, value in messages(payload[INTERFACE.size:], ATTRIBUTE)}
                link_info = {field[0] & 0x3FFF: value
                             for field, value in messages(link.get(18, b""), ATTRIBUTE)}
                name = link.get(3, b"").rstrip(b"\0").decode(errors="replace")
                if name and name != "tailscale0" and link_info.get(1, b"").rstrip(b"\0") in VPN_TYPES:
                    found.add(name)


if __name__ == "__main__":
    try:
        print(json.dumps(interfaces()))
    except (OSError, ValueError, struct.error):
        raise SystemExit("Could not read network interfaces.")
