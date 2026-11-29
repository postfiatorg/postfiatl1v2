// Test page: the real gallery and the real migration dialog, with the wallet already unlocked.
import { createRoot } from "react-dom/client";
import { useCallback, useEffect, useState } from "react";
import "../src/styles.css";
import "../src/features/profile/profile.css";
import { requestJson } from "../src/api";
import { NFTGallery } from "../src/features/profile/ProfileStudioPanels.jsx";
import { NftMigrationDialog } from "../src/features/profile/NftMigrationDialog.jsx";

const OWNER = "rPo8GkCA9YMKzuJGTHbj11kdVfPqSJHxNx";
const EXPLORER = "https://explorer.testnet.postfiat.org";

function Harness() {
  const [nfts, setNfts] = useState([]);
  const [moving, setMoving] = useState([]);
  const load = useCallback(async () => {
    const result = await requestJson("/api/profile/nfts?limit=240");
    if (result.ok) setNfts(result.body.nfts);
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  return (
    <div className="pf-page" style={{ padding: 24 }}>
      <NFTGallery minted={nfts} onMigrateAll={(list) => setMoving(list.slice(0, Number(new URLSearchParams(window.location.search).get("batch")) || list.length))} onMigrateNft={(nft) => setMoving([nft])} pftlExplorerUrl={EXPLORER} />
      {moving.length > 0 && (
        <NftMigrationDialog
          linkedWalletAddress={OWNER}
          nfts={moving}
          onClose={() => setMoving([])}
          onFinished={load}
          pftlExplorerUrl={EXPLORER}
          walletSecret={{ mnemonic: window.__SEED__ }}
        />
      )}
    </div>
  );
}

createRoot(document.getElementById("root")).render(<Harness />);
