import assert from 'node:assert/strict';

export async function resultPresentation(browser, base, output) {
  const page = await browser.newPage({viewport:{width:420, height:248}, colorScheme:'light', locale:'ru-RU', reducedMotion:'reduce'});
  try {
    await page.addInitScript(() => {
      window.isTauri = true;
      window.__SNIPTALE_APPEARANCE__ = {theme:'dark', locale:'en-US'};
      window.previewReads = [];
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        invoke: async (method, args) => {
          if (method === 'plugin:event|listen') return 1;
          if (method === 'desktop_preferences_snapshot') return new Promise(() => {});
          if (method === 'desktop_result_snapshot') return {
            screenshots:[{id:'fresh', width:320, height:240, destination:null, rejected:false, saving:false}],
            targets:[], defaultTarget:null, pending:[], sets:[], more:false, unavailable:false,
          };
          if (method === 'desktop_result_preview') {
            window.previewReads.push(args.id);
            if (window.previewReads.length === 1) return Promise.reject('busy');
            if (window.previewReads.length === 2) return new Uint8Array([0,1,2]).buffer;
            const canvas = document.createElement('canvas');
            canvas.width = 320;
            canvas.height = 240;
            const ctx = canvas.getContext('2d');
            ctx.fillStyle = '#2aa2d4';
            ctx.fillRect(0,0,320,240);
            ctx.fillStyle = '#fff';
            ctx.font = '32px sans-serif';
            ctx.fillText('Sniptale',32,80);
            const image = await new Promise(resolve => { canvas.toBlob(resolve); });
            return image.arrayBuffer();
          }
          throw new Error('Unexpected request');
        },
      };
      const observer = new MutationObserver(() => {
        const card = document.querySelector('.capture-result-window');
        if (!card) return;
        const html = document.documentElement;
        window.firstAppearance = [html.lang, html.dataset.theme, getComputedStyle(card).backgroundColor, getComputedStyle(document.body).backgroundColor];
        observer.disconnect();
      });
      observer.observe(document, {subtree:true, childList:true});
    });
    await page.goto(base.replace('/sandbox','/result'));
    await page.locator('.capture-result-preview').waitFor();
    assert.deepEqual(await page.evaluate(() => window.firstAppearance), ['en-US','dark','rgb(32, 34, 44)','rgba(0, 0, 0, 0)']);
    await page.getByText('Preview unavailable', {exact:true}).waitFor();
    const retry = page.getByRole('button', {name:'Retry', exact:true});
    await retry.focus();
    assert.ok(await page.getByRole('button', {name:'Save PNG'}).isEnabled());
    await page.screenshot({path:`${output}/result-preview-error.png`});
    await retry.press('Enter');
    const image = page.getByRole('img', {name:'Screenshot preview'});
    await image.waitFor();
    assert.ok(await image.evaluate(img => img.naturalWidth === 320 && img.clientHeight > 0));
    assert.deepEqual(await page.evaluate(() => window.previewReads), ['fresh','fresh','fresh']);
    await page.screenshot({path:`${output}/result-preview-restored.png`});
  } finally { await page.close(); }
}
