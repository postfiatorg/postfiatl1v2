import Aeneas
import FeeExtraction.Types
open Aeneas Aeneas.Std Result ControlFlow Error

/-! Hand-written meanings for the four Rust library functions that Aeneas leaves open in
`FunsExternal_Template.lean`. Each follows the Rust documentation. They are part of what the result trusts. -/

/-- `u64::try_from(x: u128)`: the same number when it fits in a `u64`, otherwise an error. -/
def U64.Insts.CoreConvertTryFromU128TryFromIntError.try_from (x : Std.U128) :
    Result (core.result.Result Std.U64 core.num.error.TryFromIntError) :=
  core.num.tryFromUScalar .U64 x

/-- `?` on an `Option`, first half: continue with the value, or stop with `None`. -/
def core.option.Option.Insts.CoreOpsTry_traitTry.branch {T : Type _} :
    Option T → Result (core.ops.control_flow.ControlFlow (Option Never) T)
  | some x => ok (.Continue x)
  | none => ok (.Break none)

/-- `?` on an `Option`, second half: the function returns `None`. -/
def core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual
    (T : Type _) : Option Never → Result (Option T)
  | _ => ok none

/-- `Result::ok`: keep the value, drop the error. -/
def core.result.Result.ok {T : Type _} {E : Type _} : core.result.Result T E → Result (Option T)
  | .Ok x => .ok (some x)
  | .Err _ => .ok none
