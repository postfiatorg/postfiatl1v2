"""Print the compact JSON size of every FastPay fence and of its certificate in a ledger record."""
import json
import sys

FENCES_FIELD = "fastpay_version_fences"
CERTIFICATE_FIELD = "certificate"


def compact_size(value):
    return len(json.dumps(value, separators=(",", ":")))


def main(path):
    ledger = json.load(open(path))
    fences = ledger[FENCES_FIELD]
    fence_bytes = [compact_size(fence) for fence in fences]
    certificate_bytes = [compact_size(fence.get(CERTIFICATE_FIELD)) for fence in fences if fence.get(CERTIFICATE_FIELD)]
    print(f"ledger_bytes {compact_size(ledger)}")
    print(f"fences {len(fences)} with_certificate {len(certificate_bytes)}")
    print(f"fence_bytes total {sum(fence_bytes)} average {sum(fence_bytes) // len(fences)}")
    print(f"certificate_bytes total {sum(certificate_bytes)} average {sum(certificate_bytes) // len(certificate_bytes)} "
          f"min {min(certificate_bytes)} max {max(certificate_bytes)}")


if __name__ == "__main__":
    main(sys.argv[1])
