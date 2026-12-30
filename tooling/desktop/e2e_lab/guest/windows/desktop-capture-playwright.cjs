// Exercise the packaged application through its real DOM and Tauri client.
const path = require('node:path');
const desktopActions = ['capture', 'reopen', 'window', 'settings-edit', 'settings-restore', 'record-start', 'record-stop', 'record-discard', 'result-enable', 'result-disable', 'result-copy', 'result-save'];
function localDocument(url) {
  return ['http://tauri.localhost/', 'http://tauri.localhost/index.html', 'tauri://localhost/', 'tauri://localhost/index.html'].includes(url);
}
async function captureScenario(context, action, request) {
  if (!desktopActions.includes(action)) throw Error('invalid-desktop-action');
  const available = context.pages();
  const matching = available.filter(page => localDocument(page.url()));
  const pages = matching.length ? matching : available.filter(page => page.url() === 'about:blank');
  if (pages.length !== 1) throw Error('desktop-page-missing-or-ambiguous');
  const page = pages[0];
  await page.waitForURL(url => localDocument(url.href), {timeout:15000});
  page.setDefaultTimeout(15000);
  let stage = 'ready';
  try {
    await page.getByRole('toolbar', {name:'Capture toolbar', exact:true}).waitFor();
    if (action.startsWith('settings-') || action === 'result-enable' || action === 'result-disable') {
      stage = 'settings-open';
      const opened = context.waitForEvent('page');
      await page.getByRole('button', {name:'Application settings', exact:true}).click();
      const settings = await opened;
      await settings.waitForURL(url => ['http://tauri.localhost/settings', 'tauri://localhost/settings'].includes(url.href));
      await settings.bringToFront();
      settings.setDefaultTimeout(15000);
      const delivery = action.startsWith('result-');
      await settings.getByRole('button', {name:delivery ? 'After capture' : 'Capture', exact:true}).click();
      const option = settings.getByRole('checkbox', {name:delivery ? 'Ask what to do after each capture' : 'Include pointer in screenshots', exact:true});
      const previous = await option.isChecked();
      const next = delivery ? action === 'result-enable' : !previous;
      stage = 'settings-apply';
      if (previous !== next) {
        await option.setChecked(next);
        await settings.getByRole('button', {name:'Apply', exact:true}).click();
      }
      await settings.getByText('No pending changes', {exact:true}).waitFor();
      await settings.screenshot({path:path.join(path.dirname(request), 'screenshots', `tauri-${action}.png`)});
      return {passed:true, previous, current:await option.isChecked()};
    }
    if (action.startsWith('record-')) {
      stage = action;
      if (action === 'record-start') {
        await page.getByRole('button', {name:'Video', exact:true}).click();
        const options = page.getByRole('button', {name:'Capture options', exact:true});
        await options.click();
        await page.getByRole('radio', {name:'Current screen', exact:true}).check();
        await page.getByRole('radio', {name:'Low', exact:true}).check();
        await options.click();
        await page.getByRole('button', {name:'Start recording', exact:true}).click();
        await page.getByRole('button', {name:'Pause', exact:true}).waitFor();
        await page.waitForFunction(() => {
          const value = globalThis.document.querySelector('.recording-clock bdi')?.textContent.split(':').map(Number);
          return value?.length === 3 && value[0] * 3600 + value[1] * 60 + value[2] >= 2;
        }, undefined, {timeout:15000});
      } else {
        // Reopening must project the same active Rust recording, rather than an idle toolbar.
        await page.getByRole('button', {name:'Pause', exact:true}).click();
        await page.getByRole('button', {name:'Resume', exact:true}).click();
        if (action === 'record-stop') {
          await page.getByRole('button', {name:'Stop and save', exact:true}).click();
          await page.getByText('Saved to your folder', {exact:true}).waitFor({timeout:45000});
        } else {
          await page.getByRole('button', {name:'Discard recording', exact:true}).click();
          const dialog = page.getByRole('dialog');
          await dialog.getByRole('button', {name:'Cancel', exact:true}).click();
          await page.getByRole('button', {name:'Pause', exact:true}).waitFor();
          await page.getByRole('button', {name:'Discard recording', exact:true}).click();
          await dialog.getByRole('button', {name:'Discard recording', exact:true}).click();
          await page.getByRole('button', {name:'Start recording', exact:true}).waitFor();
        }
      }
      await page.screenshot({path:path.join(path.dirname(request), 'screenshots', `tauri-${action}.png`)});
      await closePanel(page, action === 'record-start');
      return {passed:true, closed:true, recording:action === 'record-start', saved:action === 'record-stop', discarded:action === 'record-discard'};
    }
    const start = page.getByRole('button', {name:'Take screenshot', exact:true});
    if (action === 'capture' || action === 'window' || action === 'result-copy') {
      const options = page.getByRole('button', {name:'Capture options', exact:true});
      stage = 'options';
      await options.click();
      stage = 'source';
      await page.getByRole('radio', {name:action === 'window' ? 'Active window' : 'Current screen', exact:true}).check();
      await options.click();
      stage = 'capture';
      if (action === 'result-copy') {
        stage = action;
        const opened = context.waitForEvent('page');
        await start.click();
        return await reviewResult(await opened, action, request);
      }
      await start.click();
    }
    if (action === 'result-save') {
      stage = action;
      const opened = context.waitForEvent('page');
      await page.getByRole('button', {name:'Capture results', exact:true}).click();
      return await reviewResult(await opened, action, request);
    }
    stage = 'saved';
    await page.getByText('Saved to your folder', {exact:true}).waitFor({timeout:25000});
    if (!(await start.isEnabled())) throw Error('desktop-command-remained-pending');
    await page.screenshot({path:path.join(path.dirname(request), 'screenshots', `tauri-${action}.png`)});
    stage = 'close';
    await closePanel(page);
    return {passed:true, saved:true, closed:true, restored:action === 'reopen'};
  } catch {
    if (!page.isClosed()) {
      try { await page.screenshot({path:path.join(path.dirname(request), 'screenshots', 'tauri-failure.png')}); }
      catch { /* Keep the original failed stage when the renderer cannot provide a screenshot. */ }
    }
    throw Error(`desktop-${stage}-failed`);
  }
}
async function reviewResult(result, action, request) {
  await result.waitForURL(url => ['http://tauri.localhost/result', 'tauri://localhost/result'].includes(url.href));
  await result.getByRole('img', {name:'Screenshot preview', exact:true}).waitFor();
  const copy = action === 'result-copy';
  await result.getByRole('button', {name:copy ? 'Copy image' : 'Save PNG', exact:true}).click();
  await result.getByText(copy ? 'Image copied' : 'PNG saved', {exact:true}).waitFor();
  const pending = copy || await result.getByRole('button', {name:'Next screenshot', exact:true}).isVisible();
  await result.screenshot({animations:'disabled', path:path.join(path.dirname(request), 'screenshots', `tauri-${action}.png`)});
  await Promise.all([
    result.waitForEvent('close'),
    result.locator('footer').getByRole('button', {name:pending ? 'Keep for later' : 'Close', exact:true}).click({noWaitAfter:true})
      .catch(error => { if (!result.isClosed()) throw error; }),
  ]);
  return {passed:true, copied:copy, saved:!copy, closed:true};
}
async function closePanel(page, recording = false) {
  const name = recording ? 'Hide toolbar and keep recording' : 'Hide capture toolbar';
  await Promise.all([
    page.waitForEvent('close'),
    page.getByRole('button', {name, exact:true}).click({noWaitAfter:true})
      .catch(error => { if (!page.isClosed()) throw error; }),
  ]);
}
module.exports = {captureScenario, localDocument, desktopActions};
