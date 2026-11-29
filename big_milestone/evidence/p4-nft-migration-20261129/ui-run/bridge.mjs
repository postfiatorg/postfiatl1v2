// Test bridge: serves the two profile NFT routes with the REAL migration service, the real
// relay, the real old chain and real pinning. Only login and Postgres are replaced (one fixed
// account, a JSON file). Used to drive the real gallery and dialog in a browser.
import { createServer } from "node:http";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { profileNftMigrate, publicNftMigration, refreshPendingNftMigrations } from "../server/profile-nft-migrate.js";
import { buildDualChainProfileNftsView } from "../server/l1/dual-chain-nfts.js";

const OWNER = "rPo8GkCA9YMKzuJGTHbj11kdVfPqSJHxNx";
const DIR = "/home/postfiat/var/nft-migration";
const STORE = `${DIR}/run/harness-migrations.json`;
const relayEnv = Object.fromEntries(readFileSync("/home/postfiat/.config/tasknode/nft-migration-relay.env", "utf8").split("\n").filter((l) => l.includes("=")).map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1).trim()]));
const [pinKey, pinSecret] = readFileSync("/home/postfiat/.config/tasknode/nft-migration-pinata.keys", "utf8").trim().split(":");
const env = {
  L1_RELAY_URL: "https://postfiatfoundationv2.taila4ec45.ts.net:10000",
  L1_RELAY_TOKEN: relayEnv.L1_RELAY_TOKEN,
  PINATA_API_KEY: pinKey,
  PINATA_API_SECRET: pinSecret,
  PFTL_WSS_URL: "wss://ws.testnet.postfiat.org",
  PFTL_NETWORK_ID: "2025",
};

const inventory = JSON.parse(readFileSync(`${DIR}/run/inventory.json`, "utf8")).items;
const nftId = (tokenId) => `nft_${tokenId.slice(-8).toLowerCase()}`;
const legacy = inventory.map((item) => ({
  id: nftId(item.nftokenId),
  nftTokenId: item.nftokenId,
  walletAddress: OWNER,
  title: item.title,
  description: item.description,
  imageCid: item.imageCid,
  imageGatewayUrl: `https://pft-ipfs-testnet-clean.fly.dev/ipfs/${item.imageCid}`,
  metadataCid: item.metadataCid,
  metadataJson: { attributes: item.attributes || [] },
  status: "minted",
  migrationAvailable: true,
}));

const rows = new Map(existsSync(STORE) ? Object.entries(JSON.parse(readFileSync(STORE, "utf8"))) : []);
const store = {
  get: async (id) => rows.get(id) || null,
  save: async (id, patch) => {
    const next = { nftoken_id: id, ...(rows.get(id) || {}), ...patch, updated_at: new Date().toISOString() };
    rows.set(id, next);
    writeFileSync(STORE, JSON.stringify(Object.fromEntries(rows), null, 1));
    return next;
  },
};

// The three migrations done from the command line earlier, in the public record shape.
const ledger = JSON.parse(readFileSync(`${DIR}/run/ledger.json`, "utf8"));
const earlier = Object.entries(ledger.items || ledger)
  .filter(([, v]) => v && v.status === "minted")
  .map(([k, v]) => ({
    nftokenId: k, status: "minted", burnValidated: true, mintedHeight: Number(v.mintedHeight), targetNftId: v.targetNftId,
    migrationIssuerAccount: v.migrationIssuerAccount, targetCollectionId: v.targetCollectionId, migratedSerial: String(v.migratedSerial),
    newOwnerAccount: v.newOwnerAccount, metadataUri: v.metadataUri, metadataHash: v.metadataHash, burnTxHash: v.burnTxHash,
    claimCid: v.claimCid, mintTxHash: v.mintTxHash,
  }));

function send(res, status, body) {
  res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
  res.end(JSON.stringify(body));
}

createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  try {
    if (url.pathname === "/api/profile/nfts" && req.method === "GET") {
      const fresh = await refreshPendingNftMigrations({ rows: [...rows.values()], nfts: legacy, env, store });
      const migrationRecords = [...earlier, ...fresh.map(publicNftMigration)];
      const view = buildDualChainProfileNftsView({ legacyNfts: legacy, migrationRecords });
      send(res, 200, { ok: true, walletAddress: OWNER, nfts: view.nfts, migrations: migrationRecords, dualChainSummary: view.counts });
      return;
    }
    if (url.pathname === "/api/profile/nft/migrate" && req.method === "POST") {
      const chunks = [];
      for await (const c of req) chunks.push(c);
      const payload = JSON.parse(Buffer.concat(chunks).toString());
      const out = await profileNftMigrate({
        method: "POST", payload, session: { accountId: "harness-founder" }, linkedWalletAddress: OWNER, env, store,
        loadNft: async ({ nftId: id }) => legacy.find((n) => n.id === id) || null,
      });
      console.log(new Date().toISOString().slice(11, 19), payload.phase, payload.nftId, "->", out.status, out.body.phase || out.body.error);
      send(res, out.status, out.body);
      return;
    }
    send(res, 404, { ok: false, error: "not_found" });
  } catch (error) {
    send(res, 500, { ok: false, error: String(error?.message || error) });
  }
}).listen(5198, "127.0.0.1", () => console.log("bridge listening"));
