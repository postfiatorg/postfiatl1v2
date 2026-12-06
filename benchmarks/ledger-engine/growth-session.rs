// Compiled only into the disposable growth-fixture binary. Keep the normal
// listener and the rotating proposer in the same long-lived validator process.
fn run_growth_session(flags: &[String]) -> Result<(), String> {
    use std::io::BufRead;
    let dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
    let topology = flag_value(flags, "--topology").ok_or("missing --topology")?;
    let signer = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
    let faucet = flag_value(flags, "--faucet-key-file").ok_or("missing --faucet-key-file")?;
    let store = NodeStore::new(dir);
    let genesis = store.read_genesis().map_err(|e| e.to_string())?;
    if !matches!(
        genesis.chain_id.as_str(),
        "ledger-engine-growth-1" | "ledger-engine-growth-1000000" | "ledger-engine-growth-5000000"
    ) || genesis.ledger_engine_activation_height != Some(1)
        || flag_value(flags, "--bind-host") != Some("127.0.0.1")
    {
        return Err("requires a loopback growth fixture".into());
    }
    let mut listener = vec!["transport-validator-serve".to_owned()];
    listener.extend_from_slice(flags);
    std::thread::spawn(move || {
        if let Err(error) = run_cli(listener) {
            eprintln!("growth listener failed: {error}");
            std::process::exit(1);
        }
    });
    for line in std::io::stdin().lock().lines() {
        let height: u64 = line
            .map_err(|e| e.to_string())?
            .parse()
            .map_err(|_| "expected a block height")?;
        let batch = format!("{dir}/transfer-{height}.json");
        let artifacts = format!("{dir}/round-{height}");
        run_cli(
            [
                "batch-transfer",
                "--data-dir",
                dir,
                "--key-file",
                faucet,
                "--to",
                "pfaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "--amount",
                "100",
                "--batch-file",
                &batch,
            ]
            .map(str::to_owned)
            .into(),
        )?;
        run_cli(
            [
                "transport-peer-certified-batch-round",
                "--data-dir",
                dir,
                "--topology",
                topology,
                "--key-file",
                signer,
                "--batch-file",
                &batch,
                "--require-local-proposer",
                "--artifact-dir",
                &artifacts,
                "--height",
                &height.to_string(),
                "--timeout-ms",
                "180000",
            ]
            .map(str::to_owned)
            .into(),
        )?;
        println!("END-GROWTH-ROUND");
    }
    Ok(())
}
