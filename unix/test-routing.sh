#!/bin/bash
# CI only: two isolated gateways serving the same test address.
set -euo pipefail
ip netns add client
ip -n client link set lo up
for i in 1 2; do
  ip netns add "gw$i"
  ip -n "gw$i" link set lo up
  ip -n "gw$i" addr add 198.51.100.20/32 dev lo
  ip link add "nic$i" netns client type veth peer name peer netns "gw$i"
  ip -n client addr add "10.44.$i.2/24" dev "nic$i"
  ip -n client link set "nic$i" up
  ip -n "gw$i" addr add "10.44.$i.1/24" dev peer
  ip -n "gw$i" link set peer up
  ip -n client route add default via "10.44.$i.1" dev "nic$i" metric "$i"
  ip netns exec "gw$i" python3 -c '
import socket,sys
with socket.socket() as sock:
 sock.bind(("198.51.100.20",8080))
 sock.listen()
 while True:
  s,_=sock.accept()
  with s:
   s.recv(8192)
   s.sendall(b"HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\n"+sys.argv[1].encode())
' "$i" &
done
sleep 1
ip netns exec client python3 -c '
import json,subprocess,time
def probe():
 return subprocess.check_output(["/usr/bin/curl","-q","--noproxy","*","-fsS","--max-time","6","http://198.51.100.20:8080"]).decode()
with subprocess.Popen(["/opt/splitter/splitter","--agent"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True) as agent:
 def apply(enabled,combine=False):
  settings=dict(enabled=enabled,combine=combine,profiles={"Default":{"/usr/bin/curl":{"id":"nic2"}}})
  print(json.dumps(settings),file=agent.stdin,flush=True)
  result=json.loads(agent.stdout.readline())
  print(result,flush=True)
  assert result["live"]==enabled,result
  time.sleep(.5)
 assert probe()=="1"
 apply(True)
 assert probe()=="2","the assigned app did not switch links"
 apply(True,True)
 assert {probe(),probe()}=={"1","2"},"Combine did not use both links"
 apply(False)
 assert probe()=="1","default routing was not restored"
print("Per-app routing, Combine and stop passed")
'

