# Public Launch Boundary

The source repository is public. The current network posture remains a
controlled-testnet implementation; publication does not promote the software to
mainnet or authorize real-value custody.

The [testnet-1 bridge](../status/network-status.md#usdc-bridges) uses real
USDC on Solana mainnet. One deposit and withdrawal through Task Node were
observed on 20 December 2026. The new vault and verifier require route
renewal each Solana epoch. The old devnet's daily proving schedule and
withdrawal limits do not establish current availability.

## Controlled-Testnet Facts

- project-controlled validators are acceptable for protocol validation;
- reused machines are acceptable for controlled mechanics evidence;
- Cobalt mechanics can be green before public operator diversity exists;
- privacy-alpha can be exercised before public wallet/custodian rollout;
- write edges can remain controlled while read RPC is hardened.

## Public Launch Requirements

Public launch adds:

- independent validator placement evidence;
- stricter host/operator/legal-domain/funding-domain diversity;
- longer mixed transparent and shielded soaks;
- public write-edge abuse controls;
- external privacy and implementation review;
- custodian/exchange workflows;
- public benchmark packets for throughput claims.

Transactional indexed storage was active on the earlier controlled
devnet. Its G5 offline packet is bound to the October 21 binary, and G6 was
then open ([State And Storage](../architecture/state-and-storage.md)). Whether
either was repeated for the releases of 21 to 24 November is not recorded here.
A separate software signer process with a durable double-sign guard is
implemented on main; its deployment under two users is still open, and HSM
custody is not implemented ([Signer Policy](../runbooks/public-rpc-operator-policy.md#validator-signer-process)).
Production key custody, qualification of the exact deployed binary, independent
specialist review and deployment-specific recovery/fault drills remain
real-value requirements.

## How To Talk About It

Say what exists, cite evidence, and keep public-launch requirements in this
boundary page rather than repeating defensive caveats on every protocol page.
