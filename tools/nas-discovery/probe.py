"""Spike: which file servers announce themselves on the LAN, the way Finder (mDNS/Bonjour) and
Explorer's Network view (WS-Discovery) find them. Read only: sends two multicast queries, listens.

    python tools\\nas-discovery\\probe.py
"""
import socket, struct, time, uuid, re

def mdns(service="_smb._tcp.local", wait=3.0, to="224.0.0.251"):
    # One PTR question, unicast-response bit set so replies come straight back.
    q = struct.pack(">HHHHHH", 0, 0, 1, 0, 0, 0)
    for part in service.split("."):
        q += bytes([len(part)]) + part.encode()
    q += b"\x00" + struct.pack(">HH", 12, 0x8001)
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    s.settimeout(0.5)
    s.sendto(q, (to, 5353))
    found, end = {}, time.time() + wait
    while time.time() < end:
        try:
            data, (ip, _) = s.recvfrom(9000)
        except socket.timeout:
            continue
        names = set(re.findall(rb"[\x01-\x3f]([A-Za-z0-9 _\-]{2,63})", data))
        found.setdefault(ip, set()).update(n.decode(errors="replace") for n in names)
    return found

def wsd(wait=3.0):
    probe = f"""<?xml version="1.0" encoding="utf-8"?>
<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery">
<soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action><wsa:MessageID>urn:uuid:{uuid.uuid4()}</wsa:MessageID></soap:Header>
<soap:Body><wsd:Probe/></soap:Body></soap:Envelope>""".encode()
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    s.settimeout(0.5)
    s.sendto(probe, ("239.255.255.250", 3702))
    found, end = {}, time.time() + wait
    while time.time() < end:
        try:
            data, (ip, _) = s.recvfrom(65535)
        except socket.timeout:
            continue
        types = re.findall(rb"<[^>]*Types>([^<]*)<", data)
        found[ip] = b" ".join(types).decode(errors="replace")
    return found

if __name__ == "__main__":
    import sys
    if len(sys.argv) > 1:
        # Ask one host directly (unicast mDNS gets past a firewall that drops multicast replies).
        for svc in ("_smb._tcp.local", "_services._dns-sd._udp.local", "_device-info._tcp.local"):
            print(svc, {ip: sorted(n) for ip, n in mdns(svc, 2.0, sys.argv[1]).items()})
        sys.exit()
    print("mDNS _smb._tcp:")
    for ip, names in mdns().items():
        print(" ", ip, sorted(n for n in names if n not in ("local", "_smb", "_tcp", "_tcp.local")))
    print("WS-Discovery:")
    for ip, types in wsd().items():
        print(" ", ip, types)
