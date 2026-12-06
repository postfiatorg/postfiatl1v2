"""Read the two JSON results emitted by a resident validator round."""
import json


def read_rounds(stream, response):
    lines = []
    for line in stream:
        if line.rstrip() == "END-GROWTH-ROUND":
            response.put("".join(lines))
            lines.clear()
        else:
            lines.append(line)
    response.put(None)


def receive_round(response, height):
    raw = response.get(timeout=600)
    if raw is None:
        raise RuntimeError(f"proposer exited at height {height}")
    _, offset = json.JSONDecoder().raw_decode(raw)
    return json.loads(raw[offset:].strip())
