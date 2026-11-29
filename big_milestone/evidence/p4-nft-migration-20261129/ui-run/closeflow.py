import json,time,urllib.request
from playwright.sync_api import sync_playwright
seed=open('/home/postfiat/repos/tnseed.txt').read().strip()
def counts():
    d=json.load(urllib.request.urlopen("http://127.0.0.1:5198/api/profile/nfts")); import collections
    return dict(collections.Counter(n.get('migrationStatus') for n in d['nfts']))
with sync_playwright() as p:
    b=p.chromium.launch(); ctx=b.new_context(viewport={"width":1400,"height":1000}); pg=ctx.new_page()
    errs=[]; pg.on("pageerror", lambda e: errs.append("PAGEERROR "+str(e)[:300]))
    pg.add_init_script("window.__SEED__ = " + json.dumps(seed))
    pg.goto("http://127.0.0.1:5273/e2e-nft-harness.html?batch=2", wait_until="domcontentloaded"); pg.wait_for_selector(".pf-tile", timeout=60000); pg.wait_for_timeout(3000)
    pg.locator("button", has_text="to the new chain").filter(has_text="all").first.click(); pg.wait_for_selector(".pf-mig-dialog"); pg.wait_for_timeout(2000)
    print("ROWS:", pg.locator(".pf-mig-row strong").all_inner_texts(), "| thumbnails loaded:", pg.locator(".pf-mig-thumb img").evaluate_all("els=>els.map(e=>e.complete && e.naturalWidth>0)"))
    t0=time.time(); pg.locator(".pf-mig-dialog footer button.is-primary").click()
    # wait for the signing part to end
    pg.wait_for_function("document.querySelector('.pf-mig-note') && document.querySelector('.pf-mig-note').textContent.includes('You can close this window')", timeout=120000)
    print(f"signing part done after {time.time()-t0:.0f}s"); print("NOTE:", pg.locator(".pf-mig-note").inner_text())
    print("row states:", pg.locator(".pf-mig-row").evaluate_all("els=>els.map(e=>[...e.querySelectorAll('.pf-mig-steps li')].map(l=>l.className.replace('is-','')[0]).join(''))"))
    pg.screenshot(path="c1-minting.png")
    pg.get_by_role("button", name="Close").last.click(); pg.wait_for_timeout(4000)
    print("after closing early, badges:", pg.locator(".pf-tile-chain-badge").all_inner_texts()[:8]); print("finish buttons:", pg.get_by_role("button", name="Finish moving").count())
    pg.screenshot(path="c2-closed-early.png"); b.close()
    print("server view after close:", counts())
    # nobody is watching now: wait for the moves to finish on their own
    while time.time()-t0 < 560:
        c=counts()
        if not c.get('migrating'): break
        time.sleep(15)
    print(f"finished on their own after {time.time()-t0:.0f}s:", counts())
    b=p.chromium.launch(); pg=b.new_context(viewport={"width":1400,"height":1000}).new_page(); pg.add_init_script("window.__SEED__ = " + json.dumps(seed))
    pg.goto("http://127.0.0.1:5273/e2e-nft-harness.html", wait_until="domcontentloaded"); pg.wait_for_selector(".pf-tile", timeout=60000); pg.wait_for_timeout(5000)
    print("reopened page: migrated badges", pg.locator(".pf-tile-chain-badge.is-migrated").count(), "| header:", pg.locator(".pf-section-head p").first.inner_text()); pg.screenshot(path="c3-reopened.png")
    print("page errors", errs[:3]); b.close()
