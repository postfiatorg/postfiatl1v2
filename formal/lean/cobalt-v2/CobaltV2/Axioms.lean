import CobaltV2.Proofs
import CobaltV2.Example
import CobaltV2.Floods
import CobaltV2.Changing
import CobaltV2.Coin
import CobaltV2.Replay
import CobaltV2.KeyFaults
import CobaltV2.SettingFaults
import CobaltV2.Keys


/-! The build prints what every theorem rests on. Only Lean's own three axioms may appear. -/

#print axioms CobaltV2.quorums_share_honest
#print axioms CobaltV2.linked_no_contradiction
#print axioms CobaltV2.fully_linked_senders
#print axioms CobaltV2.Run.strong_gives_weak
#print axioms CobaltV2.exists_run
#print axioms CobaltV2.Broadcast.consistency
#print axioms CobaltV2.Broadcast.reliability
#print axioms CobaltV2.Broadcast.democracy
#print axioms CobaltV2.Broadcast.validity
#print axioms CobaltV2.Broadcast.censorship_resilience
#print axioms CobaltV2.Binary.consistency
#print axioms CobaltV2.Binary.validity
#print axioms CobaltV2.Value.consistency
#print axioms CobaltV2.Value.validity
#print axioms CobaltV2.Slots.one_order
#print axioms CobaltV2.Slots.times_rise
#print axioms CobaltV2.Slots.democracy
#print axioms CobaltV2.Slots.nothing_missing
#print axioms CobaltV2.Slots.valid_reaches_all
#print axioms CobaltV2.Slots.agreement
#print axioms CobaltV2.Slots.ratified_context
#print axioms CobaltV2.Slots.no_replay
#print axioms CobaltV2.Slots.same_below
#print axioms CobaltV2.Binary.finish_same
#print axioms CobaltV2.Value.finish_same
#print axioms CobaltV2.Slots.proof_agrees
#print axioms CobaltV2.Slots.proof_suffices
#print axioms CobaltV2.Slots.ratifier_signs
#print axioms CobaltV2.Blocks.no_due_change_missed
#print axioms CobaltV2.Blocks.same_rules
#print axioms CobaltV2.Blocks.one_per_slot
#print axioms CobaltV2.Blocks.effect_in_order
#print axioms CobaltV2.Blocks.slots_rise
#print axioms CobaltV2.Blocks.voter_knows
#print axioms CobaltV2.Blocks.can_go_on
#print axioms CobaltV2.Example.voted
#print axioms CobaltV2.Example.in_force
#print axioms CobaltV2.Example.all_steps
#print axioms CobaltV2.Example.all_may_vote
#print axioms CobaltV2.Example.liar_fails
#print axioms CobaltV2.Slots.operators_decide
#print axioms CobaltV2.Floods.honest_conts_fit
#print axioms CobaltV2.Floods.honest_all_count
#print axioms CobaltV2.Floods.restart_fits
#print axioms CobaltV2.Changing.one_order
#print axioms CobaltV2.Changing.times_rise
#print axioms CobaltV2.Changing.nothing_missing
#print axioms CobaltV2.Changing.no_due_change_missed
#print axioms CobaltV2.Changing.same_rules
#print axioms CobaltV2.Changing.two_of_six
#print axioms CobaltV2.Slots.ratified_has_holders
#print axioms CobaltV2.Changing.support_has_holders
#print axioms CobaltV2.Coin.same_coin
#print axioms CobaltV2.Coin.coin_agrees
#print axioms CobaltV2.Coin.rank_coin_agrees
#print axioms CobaltV2.Coin.ratifier_signs
#print axioms CobaltV2.Coin.gets_signature
#print axioms CobaltV2.Coin.unblocked_gets_coin
#print axioms CobaltV2.Replay.went_along
#print axioms CobaltV2.Replay.replay_right
#print axioms CobaltV2.Replay.replay_right_voted
#print axioms CobaltV2.Replay.not_its_own_admission
#print axioms CobaltV2.Replay.not_its_own_return
#print axioms CobaltV2.Keys.book_same
#print axioms CobaltV2.Keys.ratified_legal
#print axioms CobaltV2.Keys.removed_key_never_returns
#print axioms CobaltV2.Keys.last_key_stays
#print axioms CobaltV2.Keys.one_slot_each
#print axioms CobaltV2.Keys.open_for_others
#print axioms CobaltV2.KeyFaults.Old.removed_key_returns
#print axioms CobaltV2.KeyFaults.Old.one_liar_stops_all
#print axioms CobaltV2.KeyFaults.Old.same_key_twice
#print axioms CobaltV2.KeyFaults.Old.second_key_follows
#print axioms CobaltV2.KeyFaults.Between.stopping_early_blocks
#print axioms CobaltV2.KeyFaults.Between.old_allow_brings_dead_key
#print axioms CobaltV2.Keys.slots_for_keys
#print axioms CobaltV2.KeyFaults.Between.late_accept_brings_dead_key
#print axioms CobaltV2.KeyFaults.Between.two_vouchers_are_too_few
#print axioms CobaltV2.Keys.nothing_else_without_operator
#print axioms CobaltV2.SettingFaults.waiting_by_knowledge_splits
#print axioms CobaltV2.Blocks.all_judge_alike
#print axioms CobaltV2.Blocks.vote_uses_only
#print axioms CobaltV2.Slots.allow_on_demand
#print axioms CobaltV2.KeyFaults.Now.honest_dealer_gets_in
#print axioms CobaltV2.KeyFaults.Now.liar_shows_few
#print axioms CobaltV2.Slots.allow_one_key
#print axioms CobaltV2.KeyFaults.Now.first_sharing_only_breaks
#print axioms CobaltV2.Keys.leaving_is_safe
#print axioms CobaltV2.Changing.newcomer_not_misled
#print axioms CobaltV2.Coin.start_key_answers
#print axioms CobaltV2.Coin.keys_answer
