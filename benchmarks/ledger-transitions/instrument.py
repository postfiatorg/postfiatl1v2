"""Instrument the two existing validator calls in a throwaway git archive."""
from pathlib import Path
import shutil


def prepare(root):
    if (root / ".git").exists():
        raise ValueError("requires a temporary source archive")
    folder = root / "crates/execution"
    file = folder / "src/entrypoints.rs"
    source = file.read_text()
    for index, name in enumerate(("asset", "nav")):
        call = f"next_ledger.validate_{name}_state(&genesis.chain_id)"
        pos = source.index(call, source.index("fn execute_asset_transaction_with_checked_preimage("))
        if pos >= source.index("pub fn execute_atomic_swap_transaction("):
            raise ValueError("unexpected call site")
        replacement = """{
        let start = std::time::Instant::now();
        let result = CALL;
        let elapsed = start.elapsed().as_nanos();
        PROBE_TIMES.with(|cell| {
            let mut values = cell.get();
            values[INDEX] += elapsed;
            cell.set(values);
        });
        result
    }""".replace("CALL", call).replace("INDEX", str(index))
        source = source[:pos] + replacement + source[pos + len(call):]
    file.write_text(source + """
std::thread_local! {
    static PROBE_TIMES: std::cell::Cell<[u128; 2]> = const { std::cell::Cell::new([0, 0]) };
}
pub fn measure_validation_ns() -> [u128; 2] { PROBE_TIMES.with(|v| v.replace([0, 0])) }
""")
    (folder / "examples").mkdir(exist_ok=True)
    shutil.copy(Path(__file__).with_name("signed.rs"), folder / "examples")
