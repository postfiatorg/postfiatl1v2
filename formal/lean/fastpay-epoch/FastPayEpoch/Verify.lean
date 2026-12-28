import FastPayEpoch.Example
import FastPayEpoch.Money
import FastPayEpoch.Queue
import FastPayEpoch.Blocks
import FastPayEpoch.Replay
import FastPayEpoch.RunExists

/-! Axioms behind the results. Allowed: `propext`, `Classical.choice`, `Quot.sound`. -/

#print axioms FastPayEpoch.no_two_certificates
#print axioms FastPayEpoch.settled_survives
#print axioms FastPayEpoch.no_coin_spent_twice
#print axioms FastPayEpoch.coin_leaves_only_by_certificate
#print axioms FastPayEpoch.key_change_makes_no_second_certificate
#print axioms FastPayEpoch.replaced_key_is_dead
#print axioms FastPayEpoch.voted_key_counts
#print axioms FastPayEpoch.working_state_exists
#print axioms FastPayEpoch.parents_come_first
#print axioms FastPayEpoch.oldest_can_stand
#print axioms FastPayEpoch.takes_back_only_unsettled
#print axioms FastPayEpoch.same_payments_same_coins
#print axioms FastPayEpoch.conservation
#print axioms FastPayEpoch.never_more_out_than_in
#print axioms FastPayEpoch.fund_covers
#print axioms FastPayEpoch.queue_never_grows_before
#print axioms FastPayEpoch.carried_out_gets_in
#print axioms FastPayEpoch.queue_can_go_on
#print axioms FastPayEpoch.honest_order_settles
#print axioms FastPayEpoch.stuck_coin_example
#print axioms FastPayEpoch.closing_epoch_ends
#print axioms FastPayEpoch.epochs_go_on
#print axioms FastPayEpoch.other_gets_in
#print axioms FastPayEpoch.kind_turn_takes
#print axioms FastPayEpoch.ahead_while_closing
#print axioms FastPayEpoch.block_proves_votes
#print axioms FastPayEpoch.replayed_has_no_rival
#print axioms FastPayEpoch.certificate_stays_good
#print axioms FastPayEpoch.Blocks.all_judge_alike
#print axioms FastPayEpoch.Blocks.shortcut_splits
#print axioms FastPayEpoch.Blocks.votes_in_block
#print axioms FastPayEpoch.Blocks.same_closing
#print axioms FastPayEpoch.Blocks.same_price
#print axioms FastPayEpoch.Blocks.closes_iff
#print axioms FastPayEpoch.Blocks.words_inv
#print axioms FastPayEpoch.Blocks.root_comes_back
#print axioms FastPayEpoch.Blocks.closing_is_possible
#print axioms FastPayEpoch.Blocks.only_handover
#print axioms FastPayEpoch.Blocks.quorum_is_willing
#print axioms FastPayEpoch.Blocks.block_is_history
