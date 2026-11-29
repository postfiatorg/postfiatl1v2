import json,time
from playwright.sync_api import sync_playwright
seed=open('/home/postfiat/repos/tnseed.txt').read().strip()
with sync_playwright() as p:
    b=p.chromium.launch(); ctx=b.new_context(viewport={"width":1400,"height":1000}); pg=ctx.new_page()
    errs=[]; pg.on("pageerror", lambda e: errs.append("PAGEERROR "+str(e)[:300]))
    pg.add_init_script("window.__SEED__ = " + json.dumps(seed))
    pg.goto("http://127.0.0.1:5273/e2e-nft-harness.html?batch=2", wait_until="domcontentloaded"); pg.wait_for_selector(".pf-tile", timeout=60000); pg.wait_for_timeout(3000)
    btn=pg.locator("button", has_text="to the new chain").filter(has_text="all"); print("HEADER BUTTON:", btn.first.inner_text())
    btn.first.click(); pg.wait_for_selector(".pf-mig-dialog"); pg.wait_for_timeout(2500)
    print("ROWS:", pg.locator(".pf-mig-row strong").all_inner_texts()); pg.screenshot(path="b1-confirm.png")
    thumbs=pg.locator(".pf-mig-thumb img").evaluate_all("els=>els.map(e=>e.complete && e.naturalWidth>0)"); print("thumbnails loaded:", thumbs)
    t0=time.time(); pg.locator(".pf-mig-dialog footer button.is-primary").click(); last=""
    while time.time()-t0 < 560:
        state=pg.locator(".pf-mig-row").evaluate_all("els=>els.map(e=>e.className.replace('pf-mig-row is-','')+'['+[...e.querySelectorAll('.pf-mig-steps li')].map(l=>l.className.replace('is-','')[0]).join('')+']')")
        s=" ".join(state)
        if s!=last: last=s; print(f"{time.time()-t0:5.0f}s", s)
        if pg.locator(".pf-mig-summary").count(): break
        pg.wait_for_timeout(2000)
    pg.wait_for_timeout(1500); pg.screenshot(path="b2-finished.png")
    print("SUMMARY:", pg.locator(".pf-mig-summary").inner_text() if pg.locator(".pf-mig-summary").count() else "(none)")
    print("ERRORS:", pg.locator(".pf-mig-error").all_inner_texts())
    print("page errors", errs[:3], "elapsed", round(time.time()-t0)); b.close()
