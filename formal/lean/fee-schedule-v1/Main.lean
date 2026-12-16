import FeeScheduleV1.Conformance

open FeeScheduleV1

def main (args : List String) : IO UInt32 := do
  match args with
  | [] =>
      if checkAllCanonicalVectors then
        IO.println s!"fee-schedule-v1 check passed ({canonicalVectors.length} vectors)"
        return 0
      else
        IO.eprintln "fee-schedule-v1 check failed"
        return 1
  | ["--trace", path] =>
      let content ← IO.FS.readFile path
      if checkTraceText content then
        IO.println s!"fee-schedule-v1 differential oracle passed ({path})"
        return 0
      else
        IO.eprintln s!"fee-schedule-v1 differential oracle failed ({path})"
        return 1
  | _ =>
      IO.eprintln "Usage: fee_schedule_v1_check [--trace FILE]"
      return 2
