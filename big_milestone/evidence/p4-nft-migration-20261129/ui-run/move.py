import json,sys,time
from playwright.sync_api import sync_playwright
seed=open('/home/postfiat/repos/tnseed.txt').read().strip()
with sync_playwright() as p:
    b=p.chromium.launch(); ctx=b.new_context(viewport={"width":1400,"height":1000}); pg=ctx.new_page()
    errs=[]; pg.on("pageerror", lambda e: errs.append("PAGEERROR "+str(e)[:300]))
    pg.add_init_script("window.__SEED__ = " + json.dumps(seed))
    pg.goto("http://127.0.0.1:5273/e2e-nft-harness.html", wait_until="domcontentloaded"); pg.wait_for_selector(".pf-tile", timeout=60000); pg.wait_for_timeout(3000)
    tile=pg.locator(".pf-tile", has_text="Logit Stream Puri").first
    tile.get_by_role("button", name="Move to the new chain").click()
    pg.wait_for_selector(".pf-mig-dialog"); pg.wait_for_timeout(2500)
    pg.screenshot(path="m1-confirm.png")
    print("CONFIRM TEXT:", pg.locator(".pf-mig-intro").inner_text().replace("\n"," | ")[:420])
    t0=time.time()
    pg.get_by_role("button", name="Move this portrait").click()
    seen=[]; shots=0
    while time.time()-t0 < 420:
        steps=pg.locator(".pf-mig-steps li").evaluate_all("els=>els.map(e=>e.className.replace('is-','')+':'+e.textContent.trim())")
        key="|".join(steps)
        if key not in seen:
            seen.append(key); print(f"{time.time()-t0:5.0f}s", steps); shots+=1; pg.screenshot(path=f"m2-step{shots}.png")
        if pg.locator(".pf-mig-summary").count(): break
        if pg.locator(".pf-mig-error").count(): break
        pg.wait_for_timeout(1500)
    pg.wait_for_timeout(1500)
    print("SUMMARY:", pg.locator(".pf-mig-summary").inner_text() if pg.locator(".pf-mig-summary").count() else "(none)")
    print("ERROR:", pg.locator(".pf-mig-error").inner_text() if pg.locator(".pf-mig-error").count() else "(none)")
    print("PROOF:", pg.locator(".pf-mig-proof a").evaluate_all("els=>els.map(e=>e.textContent.trim()+' -> '+e.href)"))
    pg.screenshot(path="m3-finished.png")
    if pg.get_by_role("button", name="Close").count(): pg.get_by_role("button", name="Close").last.click()
    pg.wait_for_timeout(4000)
    t2=pg.locator(".pf-tile", has_text="Logit Stream Puri").first
    print("TILE AFTER:", t2.inner_text().replace("\n"," | ")[:200])
    pg.screenshot(path="m4-gallery-after.png")
    print("page errors", errs[:3], "elapsed", round(time.time()-t0))
    b.close()
