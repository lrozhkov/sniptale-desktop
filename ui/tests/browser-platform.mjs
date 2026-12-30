import assert from 'node:assert/strict';

async function captureSources(page, base) {
  const button = name => page.getByRole('button', {name, exact:true});
  const options = button('Capture options');
  const start = button('Start recording');
  const change = name => page.evaluate(value => window.panelFixture.capabilities(value), name);
  await page.goto(new URL('/tests/panel-frame-fixture.html', base).href);
  await button('Video').click();
  await change('system');
  await options.click();
  await page.getByRole('radio', {name:'Window', exact:true}).check();
  await page.getByText('Choose a window in the system dialog when you start capture.', {exact:true}).waitFor();
  assert.equal(await page.getByRole('listbox').count(), 0);
  await options.click();
  await start.click();
  await button('Choose a window…').waitFor();
  const state = await page.evaluate(() => ({
    lists:window.panelFixture.windowRequests, last:window.panelFixture.requests.at(-1),
  }));
  assert.equal(state.lists, 0);
  assert.equal(state.last.options.target, 'window');
  assert.equal(state.last.options.session?.window, undefined);
  await page.evaluate(() => window.panelFixture.cancelSelection());
  await page.getByText('Capture cancelled', {exact:true}).waitFor();
  assert.ok(await start.isEnabled());

  await change('default');
  await options.click();
  await page.getByRole('listbox').selectOption({label:'Player'});
  await page.waitForFunction(() => document.querySelector('.capture-source-label')?.textContent === 'Player');
  await options.click();
  await change('no-foreground');
  assert.ok(await start.isEnabled(), 'An explicit binding does not need a foreground window');
  await change('deny-window');
  await page.getByRole('alert').filter({hasText:'Capture permission was denied'}).waitFor();
  assert.ok(await start.isDisabled(), 'A binding never overrides a revoked permission');
  await change('system');
  await page.getByText('Clear the previous window selection in the capture options').waitFor();
  assert.ok(await start.isDisabled());
  await options.click();
  await button('Clear window selection').click();
  await page.getByText('Choose a window in the system dialog when you start capture.', {exact:true}).waitFor();
  await options.click();

  await change('screenshot-only');
  await page.getByText('This capture mode is unavailable. Select another mode').waitFor();
  assert.ok(await start.isDisabled());
  assert.ok(await button('Video').isDisabled());
  await button('Screenshot').click();
  assert.ok(await button('Take screenshot').isEnabled());
  await change('default');
  await button('Video').click();
  await start.click();
  await button('Stop and save').waitFor();
  await change('deny-video');
  await page.getByRole('alert').filter({hasText:'Capture permission was denied'}).waitFor();
  await button('Stop and save').click();
  await page.getByText('Saved to your folder', {exact:true}).waitFor();
  assert.ok(await start.isDisabled(), 'The user can finish a recording without starting a new one');
}

async function keyboardProfiles(page, base) {
  await page.goto(new URL('/result?keyboard=cmd', base).href);
  const copy = page.getByRole('button', {name:'Copy image'});
  await page.getByRole('img', {name:'Screenshot preview'}).waitFor();
  assert.equal(await copy.getAttribute('aria-keyshortcuts'), 'Meta+C');
  assert.equal(await copy.locator('kbd').textContent(), 'Cmd+C');
  await copy.focus();
  await page.keyboard.press('Meta+c');
  await page.getByText('Image copied', {exact:true}).waitFor();
  await page.keyboard.press('Meta+s');
  await page.getByText('PNG saved', {exact:true}).waitFor();

  await page.goto(new URL('/settings?keyboard=super', base).href);
  await page.getByRole('button', {name:'Shortcuts', exact:true}).click();
  const field = page.locator('.shortcut-field').first();
  await field.click();
  assert.ok(await field.evaluate(element => element === document.activeElement));
  await page.keyboard.press('Meta+k');
  await field.getByText('Super+K', {exact:true}).waitFor();
}

export async function platformScenarios(browser, base) {
  const page = await browser.newPage({viewport:{width:760, height:680}, locale:'en-US', reducedMotion:'reduce'});
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await captureSources(page, base);
    await keyboardProfiles(page, base);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
}
