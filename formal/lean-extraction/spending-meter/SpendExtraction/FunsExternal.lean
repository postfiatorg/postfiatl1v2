import Aeneas
import SpendExtraction.Types
open Aeneas Aeneas.Std Result ControlFlow Error

/-- `Option::and_then`: call the closure on the value, or stay `None`. Aeneas leaves this Rust library function open in
`FunsExternal_Template.lean`. This hand-written meaning follows the Rust documentation, and the result trusts it. -/
def core.option.Option.and_then {T : Type _} {U : Type _} {F : Type _}
    (inst : core.ops.function.FnOnce F T (Option U)) : Option T → F → Result (Option U)
  | none, _ => ok none
  | some x, f => inst.call_once f x
