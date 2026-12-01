# Chain watch (stall alarm, part 1)

Runs on the operator's machine every two minutes. It asks each validator's read
service for its status and raises the alarm when a validator does not answer or
when validators are on different blocks, two checks in a row. The alarm goes out
through the unit's `OnFailure` handler, once per problem and then once an hour
while it lasts.

It does not yet catch a chain that has simply stopped while every validator
still agrees. That needs the heartbeat block: part 2 is "no new block for ten
minutes".

Install: copy `chain_watch.py` to `~/.local/share/postfiat-chain-watch/`, copy the
two unit files to `~/.config/systemd/user/`, then
`systemctl --user enable --now postfiat-chain-watch.timer`.
