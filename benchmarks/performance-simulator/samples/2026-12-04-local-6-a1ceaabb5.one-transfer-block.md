block 4: 165,747 bytes as a record; 6 validators in the block certificate; 1 receipt(s)

| Part | Votes | Bytes | Share |
| --- | ---: | ---: | ---: |
| block certificate: votes | 5 | 34,659 | 20.9% |
| block certificate: other fields |  | 241 | 0.1% |
| prepare_qc: votes | 5 | 58,009 | 35.0% |
| prepare_qc: other fields |  | 1,186 | 0.7% |
| precommit_qc: votes | 5 | 58,019 | 35.0% |
| precommit_qc: other fields |  | 1,190 | 0.7% |
| commit: proposal |  | 11,595 | 7.0% |
| commit: schema, key, braces |  | 66 | 0.0% |
| header: batch_id |  | 109 | 0.1% |
| header: batch_kind |  | 26 | 0.0% |
| header: block_hash |  | 111 | 0.1% |
| header: certificate_id |  | 115 | 0.1% |
| header: height |  | 10 | 0.0% |
| header: parent_hash |  | 112 | 0.1% |
| header: proposer |  | 24 | 0.0% |
| header: receipt_count |  | 17 | 0.0% |
| header: state_root |  | 111 | 0.1% |
| header: view |  | 8 | 0.0% |
| header: braces and commas |  | 13 | 0.0% |
| record: receipt_ids |  | 114 | 0.1% |
| record: "header" key, braces, commas |  | 12 | 0.0% |
| total | | 165,747 | 100.0% |

block certificate vote (BlockCertificateVote): 6,929 bytes; signature 3,309 bytes decoded, public key 0 bytes decoded (0 = not carried)
| Field | Bytes |
| --- | ---: |
| accept | 13 |
| algorithm_id | 26 |
| registry_root | 114 |
| signature_hex | 6,636 |
| validator | 25 |
| vote_id | 108 |
| (keys of nested objects, braces, commas) | 7 |

prepare_qc vote (ConsensusV2Vote): 11,599 bytes; signature 3,309 bytes decoded, public key 1,952 bytes decoded (0 = not carried)
| Field | Bytes |
| --- | ---: |
| block.block_id | 109 |
| block.height | 10 |
| block.parent_block_id | 116 |
| block.payload_hash | 113 |
| block.state_root | 111 |
| domain.chain_id | 64 |
| domain.committee_epoch | 19 |
| domain.committee_root | 115 |
| domain.genesis_hash | 113 |
| domain.protocol_version | 20 |
| domain.schema | 39 |
| phase | 17 |
| round.height | 10 |
| round.view | 8 |
| schema | 37 |
| signature.algorithm_id | 26 |
| signature.public_key_hex | 3,923 |
| signature.signature_hex | 6,636 |
| signature.signer | 22 |
| validator | 25 |
| (keys of nested objects, braces, commas) | 66 |

precommit_qc vote (ConsensusV2Vote): 11,601 bytes; signature 3,309 bytes decoded, public key 1,952 bytes decoded (0 = not carried)
| Field | Bytes |
| --- | ---: |
| block.block_id | 109 |
| block.height | 10 |
| block.parent_block_id | 116 |
| block.payload_hash | 113 |
| block.state_root | 111 |
| domain.chain_id | 64 |
| domain.committee_epoch | 19 |
| domain.committee_root | 115 |
| domain.genesis_hash | 113 |
| domain.protocol_version | 20 |
| domain.schema | 39 |
| phase | 19 |
| round.height | 10 |
| round.view | 8 |
| schema | 37 |
| signature.algorithm_id | 26 |
| signature.public_key_hex | 3,923 |
| signature.signature_hex | 6,636 |
| signature.signer | 22 |
| validator | 25 |
| (keys of nested objects, braces, commas) | 66 |

transactions: batch not found (pass --batch-archive); not part of the block record
certificate file part (certificates, commit, late votes, fast payment effects) escaped in a transport frame: 172,470 bytes; with the batch 172,470 of the 4,194,304-byte frame cap, envelope fields not counted
