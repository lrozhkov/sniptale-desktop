import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright-core';
import { createServer } from 'vite';
import { resultPresentation } from './browser-presentation.mjs';
import { platformScenarios } from './browser-platform.mjs';

const root = fileURLToPath(new URL('../../.tmp/qa/ui-browser/', import.meta.url));
const server = await createServer({
  root: fileURLToPath(new URL('../', import.meta.url)),
  configFile: fileURLToPath(new URL('../vite.config.mjs', import.meta.url)),
  server: { host: '127.0.0.1', port: 0, strictPort: false },
});
const still = {animations:'disabled', fullPage:true};
async function selectedOutline(page, selector, path) {
  await page.emulateMedia({forcedColors:'active'});
  try {
    const active = page.locator(selector + '[aria-pressed=true]');
    await active.waitFor();
    await page.screenshot({path, ...still});
    return await active.evaluate(el => !el.matches(':focus-visible') &&
      getComputedStyle(el).outlineStyle === 'solid' && parseFloat(getComputedStyle(el).outlineWidth) >= 2);
  } finally {
    await page.emulateMedia({forcedColors:'none'});
  }
}
async function assertReadableChoices(popup) {
  const choices = await popup.locator('.source-option > span, .quality-options span').evaluateAll((labels) =>
    labels.map((label) => {
      const box = label.getBoundingClientRect();
      const check = label.parentElement.querySelector('.choice-check')?.getBoundingClientRect();
      const separated = !check || check.top >= box.bottom || check.bottom <= box.top ||
        check.left > box.right || check.right < box.left;
      return {text:label.textContent, readable:separated && box.height <= parseFloat(getComputedStyle(label).lineHeight)};
    }));
  assert.equal(choices.length, 7);
  assert.deepEqual(choices.filter((choice) => !choice.readable), [], 'Source ticks and unbroken quality labels need room');
}

async function assertSingleRow(toolbar, state, zoom = 1) {
  const {height, aligned, inside, distinct} = await toolbar.evaluate((bar) => {
    const bounds = bar.getBoundingClientRect();
    const slots = [...bar.querySelectorAll('.drag-handle,[data-toolbar-item],.recording-clock')]
      .map((item) => item.getBoundingClientRect()).sort((a,b) => a.left - b.left);
    // Fractional DPI can round the two edges of a centred control in opposite directions.
    return {
      height:bounds.height,
      aligned:slots.every((slot) => Math.abs(slot.top + slot.height / 2 - bounds.top - bounds.height / 2) <= 1),
      inside:slots.every((slot) => slot.width >= 24 && slot.height >= 24 && slot.left >= bounds.left && slot.right <= bounds.right),
      distinct:slots.every((slot,index) => !index || slots[index-1].right <= slot.left),
    };
  });
  assert.ok(height <= 48 * zoom && aligned && inside && distinct,
    `${state}: expected one row of visible controls, got ${JSON.stringify({height,aligned,inside,distinct})}`);
  const primary = toolbar.locator('.capture-primary');
  assert.ok(await primary.evaluate((button) => {
    const text = button.querySelector('span');
    return text.getClientRects().length ? text.scrollWidth <= text.clientWidth :
      !!button.title && !!button.getAttribute('aria-label') && !!button.querySelector('svg')?.getClientRects().length;
  }), `The main action needs a complete label or a named icon in ${state}`);
}
async function assertClearFrameEdges(page) {
  const image = await page.screenshot({omitBackground:true});
  const clear = await page.evaluate(async (data) => {
    const source = new Image();
    source.src = 'data:image/png;base64,' + data;
    await source.decode();
    const canvas = document.createElement('canvas');
    const w = canvas.width = source.width, h = canvas.height = source.height;
    const ctx = canvas.getContext('2d');
    ctx.drawImage(source, 0, 0);
    const pixels = ctx.getImageData(0, 0, w, h).data;
    const alpha = (x, y) => pixels[4 * (y * w + x) + 3];
    for (let x = 0; x < w; x++) if (alpha(x, 0) || alpha(x, h - 1)) return false;
    for (let y = 0; y < h; y++) if (alpha(0, y) || alpha(w - 1, y)) return false;
    return true;
  }, image.toString('base64'));
  assert.ok(clear, 'Toolbar and notice shadows must fade before the transparent window edge');
}
async function assertSavedNotice(page, above) {
  const panel = page.locator(`.desktop-panel-host[data-feedback-above="${above}"]`);
  const notice = panel.locator('.capture-feedback');
  await notice.waitFor();
  await page.waitForFunction(() => window.panelFixture.frames.at(-1).feedbackHeight > 0);
  const frame = await page.evaluate(() => window.panelFixture.frames.at(-1));
  const size = page.viewportSize();
  // panel_frame.rs reserves two outer margins and one gap. Use the smaller whole-pixel viewport at fractional DPI.
  const height = Math.floor(frame.height + frame.feedbackHeight + 3 * 12);
  await page.setViewportSize({width:size.width, height});
  const visible = await notice.evaluate(async (element) => {
    await Promise.all(element.getAnimations().map((animation) => animation.finished));
    const box = element.getBoundingClientRect();
    return box.top >= 0 && box.bottom <= innerHeight && element.scrollHeight === element.clientHeight;
  });
  assert.ok(visible, `A saved notice must fit ${above ? 'above' : 'below'} the toolbar without scrolling`);
  await assertClearFrameEdges(page);
  await page.setViewportSize(size);
}
async function assertMenuTextLayout(menu) {
  await menu.waitFor();
  const stable = await menu.evaluate(async (element) => {
    await Promise.all(element.getAnimations().map((animation) => animation.finished));
    const style = getComputedStyle(element);
    const box = element.getBoundingClientRect();
    return style.transform === 'none' && style.translate === 'none' && style.willChange === 'auto' &&
      box.top >= 0 && box.bottom <= innerHeight && box.left >= 0 && box.right <= innerWidth;
  });
  assert.ok(stable, 'Leave open menu text in normal layout inside the viewport');
}
async function assertIndependentSettingsPanes(page, sections) {
  const initial = page.viewportSize();
  await page.setViewportSize({width:680, height:240});
  await sections.getByRole('button', {name:'Shortcuts', exact:true}).click();
  const form = page.locator('.settings-page');
  await page.locator('.shortcut-field').first().waitFor();
  await sections.evaluate((el) => { el.scrollTop = 0; });
  await form.hover();
  await page.mouse.wheel(0, 800);
  await page.waitForFunction(() => document.querySelector('.settings-page').scrollTop > 0);
  assert.equal(await sections.evaluate((el) => el.scrollTop), 0);
  await form.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  const end = await form.evaluate((el) => el.scrollTop);
  await sections.hover();
  await page.mouse.wheel(0, 800);
  await page.waitForFunction(() => document.querySelector('.settings-navigation').scrollTop > 0);
  assert.equal(await form.evaluate((el) => el.scrollTop), end);
  assert.equal(await page.evaluate(() => document.documentElement.scrollHeight), 240);
  await sections.getByRole('button', {name:'Video', exact:true}).click();
  assert.equal(await form.evaluate((el) => el.scrollTop), 0, 'A new section starts at its heading');
  await sections.getByRole('button', {name:'General', exact:true}).click();
  await page.setViewportSize(initial);
}

async function checkApplication(browser, address, output, results) {
  const base = `http://127.0.0.1:${address.port}/sandbox`;
  await platformScenarios(browser, base);
  results.push({workflow:'source selection, permission changes and keyboard conventions', passed:true});
  for (const view of [
    { name: 'desktop-dark', width: 1440, height: 900, theme: 'dark', locale: 'en-US' },
    { name: 'desktop-light', width: 1440, height: 900, theme: 'light', locale: 'en-US' },
    { name: 'narrow-russian', width: 640, height: 820, theme: 'dark', locale: 'ru-RU' },
    { name: 'mobile-light', width: 390, height: 900, theme: 'light', locale: 'en-US' },
    { name: 'expanded-rtl-200', width: 900, height: 1000, theme: 'dark', locale: 'en-US', stress: true },
  ]) {
    const context = await browser.newContext({ viewport: { width: view.width, height: view.height },
      colorScheme: view.theme, locale: view.locale });
    context.setDefaultTimeout(5000);
    try {
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      await page.goto(base);
      const toolbar = page.getByRole('toolbar');
      await toolbar.waitFor();
      await page.evaluate(() => document.fonts.ready);
      assert.deepEqual(await page.evaluate(() => {
        const css = getComputedStyle(document.documentElement);
        return ['--panel', '--canvas', '--accent'].map((key) => css.getPropertyValue(key).trim().toLowerCase());
      }), view.theme === 'dark' ? ['#20222c','#151720','#b4b2ff'] : ['#fff','#edf0f5','#4d49c5']);
      const iconSize = await toolbar.locator('.capture-mode-switch svg').first().evaluate((element) => element.getBoundingClientRect().width);
      if (view.stress) {
        await page.getByRole('button', { name: 'Text preview', exact: true }).click();
        await page.getByRole('menuitemradio', { name: 'Expanded RTL (test)', exact: true }).click();
        await page.getByRole('button', { name: 'Panel scale', exact: true }).click();
        await page.getByRole('menuitemradio', { name: '200%', exact: true }).click();
      }
      if (view.stress) assert.equal(await toolbar.locator('.capture-mode-switch svg').first().evaluate((element) => element.getBoundingClientRect().width), iconSize * 2, 'Panel scale did not scale its icons');
      const layout = await page.evaluate(() => {
        const toolbar = document.querySelector('[role="toolbar"]').getBoundingClientRect();
        return { scrollWidth: document.documentElement.scrollWidth, width: innerWidth,
          fontLoaded: document.fonts.check('14px "Sniptale Interface"'),
          left: toolbar.left, right: toolbar.right, height: toolbar.height };
      });
      assert.ok(layout.fontLoaded, 'Bundled interface font did not load');
      assert.ok(layout.scrollWidth <= layout.width, `Page overflow in ${view.name}`);
      assert.ok(layout.left >= 0 && layout.right <= layout.width, `Toolbar overflow in ${view.name}`);
      await assertSingleRow(toolbar, view.name, view.stress ? 2 : 1);
      const grip = toolbar.locator('.drag-handle');
      assert.ok(await grip.isVisible(), `Drag handle hidden in ${view.name}`);
      await grip.scrollIntoViewIfNeeded();
      const beforeDrag = await toolbar.boundingBox();
      const gripBounds = await grip.boundingBox();
      assert.ok(gripBounds.width >= 24, 'Drag handle must retain its pointer target');
      await page.mouse.move(gripBounds.x + gripBounds.width / 2, gripBounds.y + gripBounds.height / 2);
      await page.mouse.down();
      await page.mouse.move(gripBounds.x + gripBounds.width / 2, gripBounds.y + gripBounds.height / 2 + 36, {steps:4});
      await page.mouse.up();
      // The final pointer event can arrive before React commits the new position.
      await page.waitForFunction(y => document.querySelector('[role="toolbar"]').getBoundingClientRect().y - y >= 10, beforeDrag.y);
      await page.screenshot({ path: `${output}/${view.name}.png`, fullPage: true });
      if (view.name === 'desktop-dark') {
        assert.equal(await toolbar.locator('button:not(:disabled)').evaluateAll((buttons) => buttons.filter((button) => button.tabIndex >= 0).length), 1, 'Toolbar must have one Tab entry');
        const screenshotMode = toolbar.getByRole('button', { name: 'Screenshot', exact: true });
        const videoMode = toolbar.getByRole('button', { name: 'Video', exact: true });
        await screenshotMode.focus();
        await page.keyboard.press('ArrowRight');
        assert.ok(await videoMode.evaluate((button) => button === document.activeElement));
        assert.equal(await screenshotMode.getAttribute('aria-pressed'), 'true', 'Moving focus must leave the capture mode alone');
        await page.keyboard.press('Enter');
        assert.equal(await videoMode.getAttribute('aria-pressed'), 'true');
        await page.keyboard.press('ArrowLeft');
        await page.keyboard.press('Enter');
        assert.equal(await screenshotMode.getAttribute('aria-pressed'), 'true', 'Either mode must be directly selectable');
        const mode = toolbar.locator('.capture-mode-switch button').first();
        const modeBounds = await mode.boundingBox();
        await page.mouse.move(modeBounds.x + 10, modeBounds.y + 10);
        await page.mouse.down();
        await page.waitForTimeout(160); // Allow the declared press transition to settle.
        assert.equal(await mode.evaluate((element) => getComputedStyle(element).transform), 'none', 'Press must not move the selected mode surface');
        await page.mouse.move(5, 5);
        await page.mouse.up();
        const dismiss = toolbar.getByRole('button', { name: 'Hide capture toolbar', exact: true });
        await dismiss.hover();
        await page.waitForTimeout(180);
        assert.equal(await dismiss.evaluate((element) => getComputedStyle(element).backgroundColor), 'rgba(0, 0, 0, 0)', 'Dismiss chrome must remain quiet on hover');
        const appearance = page.getByRole('button', { name: 'Appearance', exact: true });
        await appearance.click();
        assert.equal(await page.locator('html').getAttribute('data-input-mode'), 'pointer');
        assert.equal(await appearance.evaluate((element) => getComputedStyle(element).outlineStyle), 'none');
        const systemChoice = page.getByRole('menuitemradio', { name: 'System', exact: true });
        assert.equal(await systemChoice.evaluate((element) => getComputedStyle(element).outlineStyle), 'none');
        await page.screenshot({ path: `${output}/pointer-menu.png`, fullPage: true });
        await appearance.click();
        await systemChoice.waitFor({ state: 'hidden' });
        await appearance.focus();
        await page.keyboard.press('Enter');
        await page.getByRole('menuitemradio', { name: 'System', exact: true }).waitFor();
        assert.equal(await page.locator('html').getAttribute('data-input-mode'), 'keyboard');
        await page.waitForFunction(() => document.activeElement?.getAttribute('role') === 'menuitemradio');
        assert.equal(await page.locator(':focus').evaluate((element) => getComputedStyle(element).outlineStyle), 'solid');
        await page.screenshot({ path: `${output}/keyboard-menu.png`, fullPage: true });
        await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Escape');
        assert.ok(await appearance.evaluate((element) => element === document.activeElement));
        assert.equal(await page.locator('html').getAttribute('data-theme'), 'dark');
        async function scenario(name) {
          const trigger = page.getByRole('button', { name: 'Scenario', exact: true });
          await trigger.click();
          assert.equal(await trigger.getAttribute('aria-expanded'), 'true', 'A second pointer selection must reopen the focused menu');
          await page.getByRole('menuitemradio', { name, exact: true }).click();
          assert.ok(await trigger.evaluate(button => button === document.activeElement), 'Selecting a scenario restores trigger focus');
        }
        const start = () => page.getByRole('button', { name: 'Take screenshot', exact: true });
        const saved = () => page.getByText('Saved to your folder', { exact: true });
        const options = page.getByRole('button', { name: 'Capture options', exact: true });
        // A pointer release outside and cancelled Space must not open the popup.
        const optionBounds = await options.boundingBox();
        await page.mouse.move(optionBounds.x + optionBounds.width / 2, optionBounds.y + optionBounds.height / 2);
        await page.mouse.down();
        await page.mouse.move(5, 5);
        await page.mouse.up();
        assert.equal(await options.getAttribute('aria-expanded'), 'false');
        await options.focus();
        await page.keyboard.down('Space');
        await page.keyboard.press('Escape');
        await page.keyboard.up('Space');
        assert.equal(await options.getAttribute('aria-expanded'), 'false');
        await page.keyboard.down('Enter');
        await page.keyboard.down('Enter');
        assert.equal(await options.getAttribute('aria-expanded'), 'true');
        await page.keyboard.up('Enter');
        await page.keyboard.press('Escape');
        await options.click();
        assert.equal(await options.evaluate((element) => getComputedStyle(element).outlineStyle), 'none');
        const parameters = page.getByRole('dialog', { name: 'Capture options', exact: true });
        await parameters.waitFor();
        await options.click();
        await parameters.waitFor({ state: 'hidden' });
        const positionBefore = await toolbar.boundingBox();
        await start().click();
        await saved().waitFor();
        const positionAfter = await toolbar.boundingBox();
        assert.equal(positionBefore.y, positionAfter.y, 'Feedback moved the toolbar');
        assert.ok(await start().evaluate((element) => element === document.activeElement), 'Capture completion lost command focus');
        await scenario('Pending capture');
        await start().click();
        const pending = page.getByRole('button', { name: 'Select an area…', exact: true });
        assert.ok(await pending.isDisabled());
        assert.equal(await toolbar.getAttribute('aria-busy'), 'true');
        await assertSingleRow(toolbar, 'selecting');
        assert.equal(await pending.locator('.spinner').count(), 0, 'Region selection waits for the user');
        await page.screenshot({ path: `${output}/pending.png`, fullPage: true });
        await scenario('Permission denied');
        await start().click();
        await page.getByRole('alert').waitFor();
        assert.match(await page.getByRole('alert').innerText(), /permission was denied/);
        await scenario('Save failure');
        await start().click();
        await page.getByRole('alert').waitFor();
        assert.match(await page.getByRole('alert').innerText(), /Could not save to the folder/);
        assert.equal(await page.locator('.capture-countdown').count(), 0, 'Save failures require a decision');
        assert.ok(await page.locator('.capture-feedback').getByRole('button', {name:'Capture results'}).isEnabled());
        await scenario('Unsupported backend');
        assert.ok(await start().isDisabled());
        await page.getByText('Capture is not supported by this backend. No capture will start', { exact: true }).waitFor();
        await scenario('Command refused');
        await start().click();
        await page.getByRole('alert').waitFor();
        assert.match(await page.getByRole('alert').innerText(), /Another capture action/);
        assert.ok(await start().isEnabled(), 'Owner refusal must allow a later retry');
        await page.screenshot({path:`${output}/capture-command-refused.png`, ...still});
        await scenario('Connection failure');
        await page.getByRole('button', {name:'Retry', exact:true}).click();
        await page.getByRole('alert').waitFor({state:'hidden'});
        await scenario('Window became unavailable');
        await options.click();
        await parameters.getByRole('radio', {name:'Active window', exact:true}).check();
        await options.click();
        await start().click();
        await page.getByRole('alert').waitFor();
        assert.match(await page.getByRole('alert').innerText(), /No capture window/);
        assert.ok(await start().isDisabled());
        await page.screenshot({path:`${output}/capture-window-unavailable.png`, ...still});
        await options.click();
        await parameters.getByRole('radio', {name:'Current screen', exact:true}).check();
        await options.click();
        await page.getByRole('alert').waitFor({state:'hidden'});
        assert.ok(await start().isEnabled());
        await scenario('Successful capture');
        await page.getByRole('button', { name: 'Video', exact: true }).click();
        await options.click();
        const profileSummary = parameters.locator('.capture-setup-summary[data-kind=video]');
        await profileSummary.waitFor();
        const disclosure = profileSummary.locator('summary');
        assert.equal(await profileSummary.getByRole('spinbutton').isVisible(), false);
        assert.equal(await parameters.getByRole('radio').count(), 10);
        assert.ok(await parameters.evaluate((menu) => menu.scrollHeight <= menu.clientHeight), 'Quick choices fit without scrolling');
        await disclosure.focus();
        await page.keyboard.press('Enter');
        await profileSummary.getByRole('spinbutton').waitFor();
        assert.equal(await toolbar.getByRole('button', {name:'Microphone', exact:true}).getAttribute('aria-pressed'), 'true');
        assert.equal(await toolbar.getByRole('button', {name:'System audio', exact:true}).getAttribute('aria-pressed'), 'true');
        assert.ok(await parameters.getByRole('radio', {name:'\u206830\u2069 fps', exact:true}).isChecked());
        assert.equal(await profileSummary.getByRole('spinbutton').inputValue(), '3600');
        assert.ok(await profileSummary.getByRole('checkbox', {name:'Show cursor'}).isChecked());
        assert.equal(await profileSummary.getByRole('checkbox', {name:'Collect cursor and click data'}).isChecked(), false);
        await disclosure.click();
        const highQuality = parameters.getByRole('radio', { name: 'High', exact: true });
        const qualityFace = highQuality.locator('..');
        const qualityIdle = await qualityFace.evaluate((element) => getComputedStyle(element).backgroundColor);
        await highQuality.hover();
        assert.notEqual(await qualityFace.evaluate((element) => getComputedStyle(element).backgroundColor), qualityIdle, 'Unselected quality must respond to hover');
        await parameters.getByRole('radio', { name: 'High', exact: true }).check();
        assert.ok(await parameters.getByRole('radio', { name: 'High', exact: true }).isChecked());
        assert.equal((await toolbar.boundingBox()).height, layout.height, 'Video source and quality must fit the normal one-line toolbar');
        await assertReadableChoices(parameters);
        await page.screenshot({ path: `${output}/capture-parameters.png`, fullPage: true });
        await options.click();
        await parameters.waitFor({ state: 'hidden' });
        await page.getByRole('button', { name: 'Start recording', exact: true }).click();
        const pause = page.getByRole('button', { name: 'Pause', exact: true });
        await pause.waitFor();
        const recordingWidth = (await toolbar.boundingBox()).width;
        await assertSingleRow(toolbar, 'recording');
        await pause.click();
        await page.getByRole('button', { name: 'Resume', exact: true }).waitFor();
        assert.equal((await toolbar.boundingBox()).width, recordingWidth, 'Pausing must preserve recording control positions');
        await assertSingleRow(toolbar, 'paused');
        await page.screenshot({ path: `${output}/recording-paused.png`, fullPage: true });
        await page.getByRole('button', { name: 'Hide toolbar and keep recording paused', exact: true }).click();
        await page.getByRole('button', { name: 'Show toolbar', exact: true }).click();
        await page.getByRole('button', { name: 'Resume', exact: true }).click();
        await page.getByRole('button', { name: 'Discard recording', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await dialog.waitFor();
        assert.ok(await dialog.getByRole('button', { name: 'Cancel', exact: true }).evaluate((element) => element === document.activeElement));
        await page.keyboard.press('Escape');
        await dialog.waitFor({ state: 'hidden' });
        await page.getByRole('button', { name: 'Discard recording', exact: true }).click();
        await dialog.waitFor();
        // Fixture driver replaces backend state while the native modal makes product controls inert.
        await page.getByRole('button', { name: 'Reset preview', exact: true }).evaluate((element) => element.click());
        await dialog.waitFor({ state: 'hidden' });
        await page.getByRole('button', { name: 'Take screenshot', exact: true }).waitFor();
        await page.getByRole('button', { name: 'Video', exact: true }).click();
        await page.getByRole('button', { name: 'Start recording', exact: true }).click();
        await page.getByRole('button', { name: 'Stop and save', exact: true }).click();
        await saved().waitFor();
        await scenario('Save folder required');
        assert.ok(await toolbar.locator('[data-action="start"]').isDisabled());
        await page.getByText('Choose a local save folder, even if you send captures to your browser.', {exact:true}).waitFor();
        assert.ok(await page.getByRole('button', {name:'Set up capture', exact:true}).isEnabled());
        await page.screenshot({path:`${output}/capture-setup-required.png`, ...still});
        const setupWindow = page.waitForEvent('popup');
        await page.getByRole('button', {name:'Set up capture', exact:true}).click();
        const setup = await setupWindow;
        await setup.locator('.destination-field button:focus').waitFor();
        await setup.screenshot({path:`${output}/settings-capture.png`, ...still});
        await setup.close();
        assert.ok(await toolbar.locator('[data-action="start"]').isDisabled());
        const popup = page.waitForEvent('popup');
        await toolbar.getByRole('button', { name: 'Application settings', exact: true }).click();
        const settings = await popup;
        await settings.setViewportSize({ width: 680, height: 600 });
        settings.on('pageerror', (error) => errors.push(error.message));
        await settings.getByRole('heading', { name: 'Application settings', exact: true }).waitFor();
        await settings.getByRole('button', { name: 'Light', exact: true }).click();
        await page.waitForFunction(() => document.documentElement.dataset.theme === 'light');
        await settings.waitForFunction(() => document.documentElement.dataset.theme === 'light');
        assert.equal(await settings.getByRole('button', { name: 'Light', exact: true }).getAttribute('aria-pressed'), 'true');
        const section = (name) => settings.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name, exact: true }).click();
        const apply = settings.getByRole('button', { name: 'Apply', exact: true });
        const cancel = settings.getByRole('button', { name: 'Revert', exact: true });
        await section('Audio');
        await settings.locator('[data-target=audio] .menu-trigger').first().waitFor();
        await settings.screenshot({path:`${output}/settings-audio.png`, ...still});
        await section('Video');
        await settings.getByRole('button', { name: 'Quality', exact: true }).click();
        await settings.getByRole('menuitemradio', { name: 'Maximum', exact: true }).click();
        assert.ok(await apply.isEnabled(), 'Selecting quality must create an unsaved draft');
        assert.equal(await settings.locator('.settings-save-bar').getAttribute('data-dirty'), 'true');
        assert.ok(await settings.locator('.settings-save-bar').getByText('Capture profile', {exact:true}).isVisible());
        assert.ok(await settings.getByRole('group', {name:'Capture profile', exact:true}).locator('.settings-draft-dot').isVisible());
        await settings.getByRole('button', { name: 'Frame rate', exact: true }).click();
        assert.ok(await apply.isEnabled(), 'Opening a dropdown must not implicitly submit the form');
        await settings.getByRole('button', { name: 'Frame rate', exact: true }).click();
        assert.equal(await settings.getByRole('menu').count(), 0, 'Second click must close the settings dropdown');
        await settings.screenshot({ path: `${output}/settings-video.png`, fullPage: true });
        await section('Audio');
        await section('Video');
        assert.match(await settings.getByRole('button', { name: 'Quality', exact: true }).innerText(), /Maximum/);
        await cancel.click();
        assert.match(await settings.getByRole('button', { name: 'Quality', exact: true }).innerText(), /High/);
        const bitrate = settings.getByRole('spinbutton', { name: 'Video bitrate', exact: true });
        await bitrate.fill('18');
        await settings.getByRole('button', { name: 'Scenario', exact: true }).click();
        await settings.getByRole('menuitemradio', { name: 'Save failure', exact: true }).click();
        await apply.click();
        assert.match(await settings.getByRole('alert').innerText(), /could not be saved/);
        assert.equal(await bitrate.inputValue(), '18', 'Save failure must retain the draft');
        await section('After capture');
        assert.equal(await settings.getByRole('alert').count(), 0, 'The fixture must keep profile failures in the profile');
        await section('Video');
        assert.match(await settings.getByRole('alert').innerText(), /could not be saved/);
        await settings.getByRole('button', { name: 'Scenario', exact: true }).click();
        await settings.getByRole('menuitemradio', { name: 'Applying', exact: true }).click();
        assert.ok(await bitrate.isDisabled());
        assert.ok(await apply.isDisabled());
        await settings.getByRole('button', { name: 'Scenario', exact: true }).click();
        await settings.getByRole('menuitemradio', { name: 'Unavailable', exact: true }).click();
        assert.ok(await bitrate.isDisabled());
        await settings.getByRole('button', { name: 'Scenario', exact: true }).click();
        await settings.getByRole('menuitemradio', { name: 'Ready', exact: true }).click();
        await apply.click();
        assert.ok(await apply.isDisabled());
        await section('Shortcuts');
        const shortcut = settings.getByRole('button', { name: 'Capture region', exact: true });
        const shortcutDescription = await shortcut.getAttribute('aria-describedby');
        assert.ok(shortcutDescription, 'Assigned shortcuts must expose their value to assistive technology');
        assert.equal(await settings.locator(`[id="${shortcutDescription}"]`).innerText(), 'Ctrl+Shift+S');
        await shortcut.click();
        await settings.keyboard.press('Escape');
        assert.match(await shortcut.innerText(), /Ctrl\+Shift\+S/);
        await shortcut.click();
        await settings.keyboard.press('k');
        await settings.keyboard.press('Escape');
        assert.match(await shortcut.innerText(), /Ctrl\+Shift\+S/);
        await shortcut.click();
        await settings.keyboard.press('Control+Shift+R');
        assert.equal(await settings.locator('.shortcut-field[aria-invalid="true"]').count(), 2);
        await settings.screenshot({path:`${output}/settings-shortcut-conflict.png`, ...still});
        assert.ok(await apply.isDisabled());
        await shortcut.click();
        await settings.keyboard.press('Control+Alt+K');
        assert.match(await shortcut.innerText(), /Ctrl\+Alt\+K/);
        await shortcut.click();
        await settings.keyboard.press('Tab');
        assert.ok(await shortcut.evaluate((element) => element !== document.activeElement), 'Shortcut editing must allow Tab navigation');
        await settings.screenshot({ path: `${output}/settings-shortcuts.png`, fullPage: true });
        await cancel.click();
        assert.match(await shortcut.innerText(), /Ctrl\+Shift\+S/);
        await section('After capture');
        await settings.locator('.settings-page').getByRole('button', {name:'Result destination', exact:true}).click();
        await settings.getByRole('menuitemradio', {name:'Preview browser — Personal', exact:true}).click();
        const destination = settings.locator('.settings-page').getByRole('button', {name:'Result destination', exact:true});
        const selectedDescription = await destination.getAttribute('aria-describedby');
        assert.ok(selectedDescription);
        assert.equal(await settings.locator(`[id="${selectedDescription}"]`).textContent(), 'Preview browser — Personal');
        await settings.getByRole('radio', {name:'Save to library automatically', exact:true}).check();
        await settings.getByRole('radio', {name:'Ask what to do after each capture', exact:true}).check();
        assert.ok(await settings.locator('.delivery-summary').isVisible());
        await settings.screenshot({path:`${output}/settings-delivery.png`, fullPage:true});
        await apply.click();
        assert.ok(await apply.isDisabled());
        await section('General');
        await settings.getByRole('button', { name: 'Language', exact: true }).click();
        const language = settings.getByRole('button', { name: 'Language', exact: true });
        assert.equal(await language.evaluate((element) => getComputedStyle(element).outlineStyle), 'none');
        await settings.screenshot({ path: `${output}/settings-language-menu.png`, fullPage: true });
        await settings.getByRole('menuitemradio', { name: 'Русский', exact: true }).click();
        await page.waitForFunction(() => document.documentElement.lang === 'ru');
        await settings.getByRole('heading', { name: 'Настройки приложения', exact: true }).waitFor();
        await settings.evaluate(() => document.fonts.ready);
        await settings.screenshot({ path: `${output}/application-settings.png`, fullPage: true });
        await settings.close();
        results.push({ workflow: 'success, pending, failures, unsupported, recording, pause/reopen, discard cancellation, stop', passed: true });
      }
      if (view.name === 'narrow-russian') {
        await toolbar.getByRole('button', {name:'Видео', exact:true}).click();
        await assertSingleRow(toolbar, 'Russian video');
        const options = toolbar.getByRole('button', {name:'Параметры захвата', exact:true});
        await options.click();
        const quality = page.getByRole('radio', {name:'Сбалансированное', exact:true}).locator('..');
        const popup = page.getByRole('dialog', {name:'Параметры захвата', exact:true});
        await popup.waitFor();
        await popup.evaluate(async (element) => { await Promise.all(element.getAnimations().map((a) => a.finished)); });
        const bar = await toolbar.boundingBox();
        const menu = await popup.boundingBox();
        assert.ok(menu.y >= bar.y + bar.height || menu.y + menu.height <= bar.y, 'Capture options must clear all toolbar rows');
        await quality.scrollIntoViewIfNeeded();
        assert.ok(await quality.evaluate((element) => element.scrollWidth <= element.clientWidth), 'Russian quality label must fit in the video popup');
        await assertReadableChoices(popup);
        await page.screenshot({path:`${output}/capture-video-narrow-russian.png`, animations:'disabled'});
        await popup.locator('summary').click();
        const delivery = popup.locator('.capture-setup-delivery');
        await delivery.scrollIntoViewIfNeeded();
        assert.ok(await delivery.evaluate((el) => {
          const box = el.getBoundingClientRect();
          const surface = el.closest('[role=dialog]').getBoundingClientRect();
          return box.top >= surface.top && box.bottom <= surface.bottom && box.bottom <= innerHeight;
        }), 'The last row must be reachable in the open menu');
        await page.screenshot({path:`${output}/capture-summary-narrow-russian.png`, animations:'disabled'});
        await popup.getByRole('radio', {name:'Текущий экран', exact:true}).check();
        await options.click();
        await assertSingleRow(toolbar, 'Russian display');
        await toolbar.getByRole('button', {name:'Начать запись', exact:true}).click();
        const pause = toolbar.getByRole('button', {name:'Пауза', exact:true});
        await pause.waitFor();
        await assertSingleRow(toolbar, 'Russian stop and save');
        await pause.click();
        await toolbar.getByRole('button', {name:'Продолжить', exact:true}).waitFor();
        await assertSingleRow(toolbar, 'Russian resume');
        await toolbar.getByRole('button', {name:'Остановить и сохранить', exact:true}).click();
        await page.getByText('Файл сохранён в папку', {exact:true}).waitFor();
      }
      if (view.name === 'mobile-light') {
        await toolbar.getByRole('button', {name:'Video', exact:true}).click();
        await assertSingleRow(toolbar, 'compact video');
        await toolbar.getByRole('button', {name:'Start recording', exact:true}).click();
        const pause = toolbar.getByRole('button', {name:'Pause', exact:true});
        await pause.waitFor();
        await assertSingleRow(toolbar, 'compact recording');
        await pause.click();
        await toolbar.getByRole('button', {name:'Resume', exact:true}).waitFor();
        await assertSingleRow(toolbar, 'compact paused');
        await toolbar.getByRole('button', {name:'Stop and save', exact:true}).click();
        await page.getByText('Saved to your folder', {exact:true}).waitFor();
      }
      if (['narrow-russian', 'mobile-light'].includes(view.name) || view.stress) {
        const ru = view.locale === 'ru-RU';
        if (!view.stress) {
          await page.getByRole('button', {name:ru ? 'Сценарий' : 'Scenario', exact:true}).click();
          await page.getByRole('menuitemradio', {name:ru ? 'Камера стала недоступна' : 'Camera became unavailable'}).click();
        }
        await toolbar.locator('.capture-mode-switch button').last().click();
        await toolbar.getByRole('button', {name:/Capture options|Параметры захвата/}).click();
        await page.locator('.source-option input[value=window]').check();
        const picker = page.locator('.record-window select');
        await picker.selectOption({label:'Sniptale Studio — Chromium'});
        const edit = page.locator('.window-presets button');
        await edit.click();
        await page.locator('.record-window input[type=number]').first().fill('1132');
        await page.locator('.record-window button[type=submit]').click();
        await page.waitForFunction(() => document.querySelector('.window-presets button')?.getAttribute('aria-pressed') === 'true');
        await assertSingleRow(toolbar, view.name + ' selected window', view.stress ? 2 : 1);
        const actionText = toolbar.locator('.capture-primary span');
        if (!view.stress && await actionText.isVisible()) {
          assert.ok(await actionText.evaluate(el => el.scrollWidth <= el.clientWidth), 'A window title must not truncate the Record action');
        }
        await page.locator('.record-window').scrollIntoViewIfNeeded();
        await page.screenshot({path:`${output}/capture-custom-${view.name}.png`, ...still});
        assert.ok(await page.locator('.record-window').evaluate((node) => node.scrollWidth <= node.clientWidth));
        await page.locator('.window-add select').selectOption({label:'Player'});
        await page.locator('.window-members').waitFor();
        assert.equal(await toolbar.locator('.session-dot').count(),0);
        assert.equal(await toolbar.locator('.source-count').textContent(),'2');
        await assertSingleRow(toolbar, view.name + ' additional window', view.stress ? 2 : 1);
        await page.screenshot({path:`${output}/capture-set-${view.name}.png`, ...still});
        const windowMarked = !view.stress && await selectedOutline(page,'.window-chip',`${output}/windows-contrast-${view.name}.png`);
        await page.keyboard.press('Escape');
        await toolbar.locator('[data-audio=camera]').click();
        await page.locator('.camera-list input').first().check();
        await page.locator('.camera-settings input').check();
        await page.locator('.camera-settings button').click();
        await page.locator('.camera-settings select').selectOption({index:1});
        await page.screenshot({path:`${output}/capture-camera-${view.name}.png`, ...still});
        assert.ok(await page.locator('.session-audio').evaluate(el => el.scrollWidth <= el.clientWidth));
        if (!view.stress) {
          const cameras = page.locator('.camera-list');
          await cameras.getByRole('checkbox', {name:/Studio Camera/}).check();
          const cameraMarked = await selectedOutline(page,'.camera-list button',`${output}/camera-contrast-${view.name}.png`);
          await page.getByRole('button', {name:ru ? 'Обновить список камер' : 'Refresh cameras'}).click();
          await cameras.getByRole('checkbox', {name:/Studio Camera/}).waitFor({state:'detached'});
          const label = await cameras.locator('bdi').last().textContent();
          await page.screenshot({path:`${output}/camera-unplugged-${view.name}.png`, ...still});
          assert.deepEqual({windowMarked, cameraMarked, label}, {
            windowMarked:true, cameraMarked:true, label:ru ? 'Камера недоступна' : 'Camera unavailable',
          }, 'Show the active source in high contrast and identify a disconnected camera');
          // Removing the unavailable entry changes which checkbox is last.
          const missing = cameras.getByRole('checkbox', {name:label, exact:true});
          assert.ok(await missing.isChecked());
          await missing.click();
          await missing.waitFor({state:'detached'});
          assert.equal(await cameras.getByRole('checkbox').count(),1);
          assert.ok(await cameras.getByRole('checkbox', {name:'HD Camera'}).isChecked());
        }
        await page.keyboard.press('Escape');
      }
      if (view.name !== 'desktop-dark' && !view.stress) {
        const settings = await context.newPage();
        await settings.goto(base.replace('/sandbox', '/settings?preview=1'));
        const russian = view.locale.startsWith('ru');
        const navigation = settings.getByRole('navigation', { name: russian ? 'Разделы настроек' : 'Settings sections' });
        for (const name of russian ? ['Общие', 'Захват', 'Видео', 'Звук', 'Сочетания клавиш', 'После захвата'] : ['General', 'Capture', 'Video', 'Audio', 'Shortcuts', 'After capture']) {
          await navigation.getByRole('button', { name, exact: true }).click();
          assert.ok(await settings.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `Settings overflow in ${view.name}: ${name}`);
        }
        await settings.screenshot({ path: `${output}/settings-${view.name}.png`, fullPage: true });
        await settings.close();
      }
      assert.deepEqual(errors, [], `Browser errors in ${view.name}`);
      results.push({ view: view.name, ...layout, passed: true });
    } finally { await context.close(); }
  }
  // Exercise the actual desktop settings adapter through Tauri's official IPC mock.
  const context = await browser.newContext({ viewport:{width:680, height:700}, colorScheme:'light' });
  try {
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${address.port}/tests/desktop-settings-fixture.html`);
    const sections = page.getByRole('navigation', {name:'Settings sections'});
    await sections.waitFor();
    const build = sections.getByText('0.2.3-alpha.4 · #321.2 · abcdef0123', {exact:true});
    assert.ok(await build.isVisible());
    assert.ok(await build.evaluate((element) => element.scrollWidth <= element.clientWidth));
    await page.getByRole('button', {name:'Language', exact:true}).click();
    await assertMenuTextLayout(page.getByRole('menu'));
    await page.keyboard.press('Escape');
    await assertIndependentSettingsPanes(page, sections);
    await page.getByRole('button', {name:'Light', exact:true}).click();
    await page.waitForFunction(() => window.settingsFixture.preferenceWrites.length === 1);
    await page.getByRole('button', {name:'Dark', exact:true}).click();
    assert.equal(await page.evaluate(() => window.settingsFixture.preferenceWrites.length), 1, 'A later preference intent must wait for the earlier write');
    await page.evaluate(() => window.settingsFixture.releasePreferences());
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    assert.deepEqual(await page.evaluate(() => window.settingsFixture.preferenceWrites), [{theme:'light'}, {theme:'dark'}]);
    await sections.getByRole('button', {name:'Capture', exact:true}).click();
    await page.getByRole('button', {name:'Change folder…', exact:true}).click();
    await page.getByText('D:\\Captures', {exact:true}).waitFor();
    await sections.getByRole('button', {name:'Video', exact:true}).click();
    const bitrate = page.getByRole('spinbutton', {name:'Video bitrate', exact:true});
    await bitrate.fill('24');
    await page.evaluate(() => { window.settingsFixture.failure = 'recording-busy'; });
    await page.getByRole('button', {name:'Apply', exact:true}).click();
    assert.match(await page.getByRole('alert').innerText(), /Stop the recording/);
    assert.equal(await bitrate.inputValue(), '24');
    await sections.getByRole('button', {name:'After capture', exact:true}).click();
    assert.equal(await page.getByRole('alert').count(), 0, 'A profile refusal must stay with its own draft');
    await sections.getByRole('button', {name:'Video', exact:true}).click();
    assert.match(await page.getByRole('alert').innerText(), /Stop the recording/);
    await page.screenshot({path:`${output}/settings-owner-refusal.png`, fullPage:true});
    await page.evaluate(() => { window.settingsFixture.failure = ''; });
    await page.getByRole('button', {name:'Apply', exact:true}).click();
    await page.waitForFunction(() => window.settingsFixture.writes === 1);
    await page.getByRole('button', {name:'Apply', exact:true}).waitFor({state:'visible'});
    await page.waitForFunction(() => document.querySelector('button[type="submit"]')?.disabled);
    await sections.getByRole('button', {name:'After capture', exact:true}).click();
    await page.locator('.settings-page').getByRole('button', {name:'Result destination', exact:true}).click();
    await page.getByRole('menuitemradio', {name:'Chrome — Personal', exact:true}).click();
    await page.getByRole('button', {name:'Apply', exact:true}).click();
    await page.waitForFunction(() => window.settingsFixture.deliveryWrites === 1);
    const ask = page.getByRole('radio', {name:'Ask what to do after each capture', exact:true});
    await ask.check();
    await page.evaluate(async () => { const {emit} = await import('/node_modules/@tauri-apps/api/event.js'); await emit('desktop-settings-section','capture'); });
    await page.locator('.destination-field button:focus').waitFor();
    await sections.getByRole('button', {name:'After capture', exact:true}).click();
    assert.ok(await ask.isChecked(), 'Navigation to a folder must preserve other drafts');
    await sections.getByRole('button', {name:'Video', exact:true}).click();
    await bitrate.fill('32');
    await page.getByRole('button', {name:'Apply', exact:true}).click();
    await page.waitForFunction(() => window.settingsFixture.writes === 2);
    await page.waitForFunction(() => document.querySelector('button[type="submit"]')?.disabled);
    await sections.getByRole('button', {name:'After capture', exact:true}).click();
    assert.ok(await ask.isChecked(), 'Applying the capture profile must preserve unsaved delivery edits');
    assert.ok(await page.getByRole('button', {name:'Apply', exact:true}).isEnabled());
    await sections.getByRole('button', {name:'Video', exact:true}).click();
    assert.equal(await bitrate.inputValue(), '32');
    // Only delivery remains dirty. Closing must still protect that independent form.
    await page.evaluate(async () => { const {emit} = await import('/node_modules/@tauri-apps/api/event.js'); await emit('tauri://close-requested'); });
    const dialog = page.getByRole('dialog', {name:'Discard changes?', exact:true});
    await dialog.waitFor();
    assert.ok(await dialog.getByRole('button', {name:'Cancel'}).evaluate(el => document.activeElement === el));
    await page.screenshot({path:`${output}/settings-unsaved-close.png`, ...still});
    await dialog.getByRole('button', {name:'Cancel', exact:true}).click();
    assert.equal(await bitrate.inputValue(), '32');
    assert.equal(await page.evaluate(() => window.settingsFixture.closed), false);
    await page.evaluate(async () => { const {emit} = await import('/node_modules/@tauri-apps/api/event.js'); await emit('tauri://close-requested'); });
    await dialog.getByRole('button', {name:'Discard changes', exact:true}).click();
    await page.waitForFunction(() => window.settingsFixture.closed);
    assert.deepEqual(errors, []);
    results.push({workflow:'desktop settings adapter, ordered preferences, owner refusal/retry, independent delivery draft and dirty-close confirmation', passed:true});
  } finally { await context.close(); }

  const panelContext = await browser.newContext({viewport:{width:760,height:500}, deviceScaleFactor:1.5, colorScheme:'dark'});
  panelContext.setDefaultTimeout(5000);
  try {
    const page = await panelContext.newPage();
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${address.port}/tests/panel-frame-fixture.html`);
    const toolbar = page.getByRole('toolbar');
    await toolbar.waitFor();
    assert.equal(await page.locator('body').evaluate((element) => getComputedStyle(element).backgroundColor), 'rgba(0, 0, 0, 0)');
    await page.waitForFunction(() => window.panelFixture.frames.length > 0);
    assert.equal(await page.evaluate(() => window.panelFixture.frames[0].first), true);
    assert.equal(await page.evaluate(() => window.panelFixture.frames[0].pixelRatio), 1.5);
    await toolbar.locator('.capture-result-count').waitFor();
    assert.equal(await toolbar.locator('.capture-result-count').innerText(), '2');
    await page.screenshot({path:`${output}/native-panel-shell.png`, omitBackground:true});
    await page.evaluate(() => window.panelFixture.resultsChanged(1));
    await page.waitForFunction(() => document.querySelector('.capture-result-count')?.innerText === '1');
    await page.evaluate(() => window.panelFixture.resultsChanged(66));
    await toolbar.locator('.capture-result-count').waitFor({state:'detached'});
    await page.evaluate(() => window.panelFixture.resultsChanged(2));
    await toolbar.locator('.capture-result-count').waitFor();
    await page.setViewportSize({width:480, height:500});
    await assertSingleRow(toolbar, 'compact desktop');
    const grip = toolbar.locator('.drag-handle');
    await grip.waitFor({state:'visible'});
    await grip.click({button:'right'});
    await grip.click();
    assert.equal(await page.evaluate(() => window.panelFixture.dragCalls), 0, 'Clicks alone must not move the panel');
    await grip.hover();
    await page.mouse.down();
    assert.equal(await grip.getAttribute('data-grabbed'), 'true', 'Show capture on press, before the first move');
    await page.mouse.move(160, 100);
    await page.waitForFunction(() => window.panelFixture.dragCalls === 1);
    await page.mouse.move(400, 180);
    await page.waitForFunction(() => window.panelFixture.dragCalls === 2);
    await page.mouse.up();
    assert.equal(await grip.getAttribute('data-grabbed'), null);
    await page.mouse.move(320, 32);
    const [first, second] = await page.evaluate(() => window.panelFixture.grips);
    assert.ok(first.x > 0 && first.y > 0 && first.x < 48 && first.y < 48, 'Use the grab point relative to the toolbar');
    assert.deepEqual(first, second, 'Keep the same grip while crossing other controls');
    await page.screenshot({path:`${output}/native-panel-compact-drag.png`, omitBackground:true});
    await page.setViewportSize({width:760, height:500});

    await page.evaluate(() => { window.panelFixture.above = true; window.panelFixture.delayMenu = true; });
    const options = toolbar.getByRole('button', {name:'Capture options', exact:true});
    await options.click();
    await page.waitForFunction(() => !!window.panelFixture.releaseMenu);
    const pendingMenu = page.locator('[data-floating-surface]');
    assert.ok(await pendingMenu.evaluate((menu) => menu.scrollHeight > 0 && getComputedStyle(menu).visibility === 'hidden'),
      'Measure the menu without showing a clipped frame before the desktop has made room');
    await page.evaluate(() => { window.panelFixture.delayMenu = false; window.panelFixture.releaseMenu(); });
    await page.waitForFunction(() => document.querySelector('.desktop-panel-host')?.getAttribute('style')?.includes('332px'));
    const popup = page.getByRole('dialog', {name:'Capture options', exact:true});
    await popup.waitFor();
    await assertMenuTextLayout(popup);
    assert.equal(await page.evaluate(() => window.panelFixture.dragCalls), 2, 'Stop moving on release');
    const popupBounds = await popup.boundingBox();
    assert.ok(popupBounds.y >= 0 && popupBounds.y+popupBounds.height <= 500, 'Expanded panel options must fit above the toolbar');
    await page.screenshot({path:`${output}/native-panel-options-above.png`, omitBackground:true});
    await page.evaluate(() => { window.panelFixture.releaseMenu = undefined; window.panelFixture.delayClose = true; });
    const anchored = await toolbar.boundingBox();
    await page.keyboard.press('Escape');
    await popup.waitFor({state:'hidden'});
    await page.waitForFunction(() => !!window.panelFixture.releaseMenu);
    assert.deepEqual(await toolbar.boundingBox(), anchored, 'Closing a popup keeps the toolbar still during the native update');
    await page.evaluate(() => { window.panelFixture.delayClose = false; window.panelFixture.releaseMenu(); });
    await page.waitForFunction(() => !window.panelFixture.frames.at(-1).overlayHeight);
    await page.evaluate(() => new Promise(resolve => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    }));
    assert.deepEqual(await toolbar.boundingBox(), anchored, 'The same screen position survives the native reply');
    await page.evaluate(() => { window.panelFixture.above = false; window.dispatchEvent(new Event('resize')); });
    await options.click();
    await page.waitForFunction(() => document.querySelector('.desktop-panel-host')?.style.getPropertyValue('--panel-top') === '12px');
    await page.keyboard.press('Escape');
    await popup.waitFor({state:'hidden'});
    await page.evaluate(() => { window.panelFixture.rejectDrag = true; });
    await grip.hover();
    await page.mouse.down();
    await page.mouse.move(110, 108);
    const failure = page.locator('.panel-window-failure');
    await failure.waitFor();
    await page.mouse.move(180, 96);
    await page.mouse.up();
    await page.evaluate(() => { window.panelFixture.rejectDrag = false; });
    await failure.getByRole('button').click();
    await failure.waitFor({state:'hidden'});
    assert.equal(await page.evaluate(() => window.panelFixture.dragCalls), 3, 'Retry must only measure the frame');
    await grip.hover();
    await page.mouse.down();
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await page.mouse.move(260, 100);
    await page.mouse.up();
    await page.evaluate(() => new Promise(resolve => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    }));
    assert.equal(await page.evaluate(() => window.panelFixture.dragCalls), 3, 'Window blur cancels the gesture');
    const before = await toolbar.boundingBox();
    await page.getByRole('button', {name:'Take screenshot', exact:true}).click();
    await page.getByText('Saved to your folder', {exact:true}).waitFor();
    await assertSavedNotice(page, false);
    const after = await toolbar.boundingBox();
    assert.equal(after.y, before.y, 'Feedback must not move the toolbar inside its returned frame');
    await page.evaluate(() => { window.panelFixture.delayCommand = true; });
    await page.getByRole('button', {name:'Take screenshot', exact:true}).click();
    await page.waitForFunction(() => !!window.panelFixture.releaseCommand);
    assert.equal(await page.getByText('Saved to your folder', {exact:true}).isVisible(), false, 'A previous save must not appear as completion of a pending command');
    assert.equal(await page.locator('[data-action="start"]').isEnabled(), false);
    assert.equal(await toolbar.getAttribute('aria-busy'), 'true');
    assert.equal(await options.isEnabled(), false);
    assert.equal(await toolbar.getByRole('button', {name:'Video', exact:true}).isEnabled(), false);
    await page.screenshot({path:`${output}/native-panel-pending-next-capture.png`, omitBackground:true});
    await page.emulateMedia({reducedMotion:'reduce'});
    assert.ok(await toolbar.locator('.capture-pending-static').isVisible(), 'A static waiting icon must remain in reduced motion');
    assert.equal(await toolbar.locator('.capture-pending-spinner').isVisible(), false);
    await page.emulateMedia({reducedMotion:'no-preference'});
    await page.waitForFunction(() => window.panelFixture.frames.at(-1).feedbackHeight === 0);
    await page.evaluate(() => {
      window.panelFixture.above = true;
      window.panelFixture.delayCommand = false;
      window.panelFixture.releaseCommand();
    });
    await page.getByText('Saved to your folder', {exact:true}).waitFor();
    await assertSavedNotice(page, true);
    await page.getByRole('button', {name:'Open save folder'}).click();
    await page.waitForFunction(() => window.panelFixture.requests.some(r => r.command === 'open-folder' && Number.isSafeInteger(r.expectedEpoch)));
    await page.locator('.capture-receipt').waitFor({state:'detached'});
    await page.evaluate(() => { window.panelFixture.above = false; });
    await toolbar.getByRole('button', {name:'Application settings', exact:true}).click();
    await page.waitForFunction(() => window.panelFixture.settingsOpened);
    await toolbar.getByRole('button', {name:'Video', exact:true}).click();
    await toolbar.getByRole('button', {name:'Choose microphone'}).click();
    await page.getByRole('radio', {name:'USB Microphone', exact:true}).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('button', {name:'Start recording', exact:true}).click();
    await page.getByRole('button', {name:'Discard recording', exact:true}).click();
    const discard = page.getByRole('dialog');
    await discard.waitFor();
    assert.ok(await discard.getByRole('button', {name:'Cancel'}).evaluate(el => document.activeElement === el));
    await page.waitForFunction(() => window.panelFixture.frames.at(-1).modal);
    assert.equal(await discard.evaluate((element) => getComputedStyle(element, '::backdrop').backgroundColor), 'rgba(0, 0, 0, 0)', 'A native floating dialog must not paint a rectangular desktop backdrop');
    await page.screenshot({path:`${output}/native-panel-discard.png`, omitBackground:true});
    await discard.getByRole('button', {name:'Cancel', exact:true}).click();
    await page.waitForFunction(() => !window.panelFixture.frames.at(-1).modal);
    assert.ok(await page.evaluate(() => window.panelFixture.frames.length < 30), 'Panel measurements must settle instead of looping');
    await toolbar.getByRole('button', {name:'Hide toolbar and keep recording', exact:true}).click();
    await page.waitForFunction(() => window.panelFixture.closed);
    assert.deepEqual(errors, []);
    results.push({workflow:'real desktop panel host, transparent background, scaled frame request, above popup, feedback, separate settings and discard sizing', passed:true});
  } finally { await panelContext.close(); }

  const receiptPage = await browser.newPage({viewport:{width:560, height:280}, locale:'en-US'});
  try {
    receiptPage.setDefaultTimeout(5000);
    await receiptPage.clock.install();
    await receiptPage.goto(`http://127.0.0.1:${address.port}/tests/panel-frame-fixture.html`);
    const capture = receiptPage.getByRole('button', {name:'Take screenshot', exact:true});
    const receipt = receiptPage.locator('.capture-receipt[data-ready=true]');
    const countdown = receipt.locator('.capture-countdown');
    await capture.click();
    await receipt.waitFor();
    await countdown.waitFor();
    assert.equal(await countdown.getAttribute('aria-hidden'), 'true');
    await receipt.hover();
    assert.equal(await countdown.evaluate((el) => getComputedStyle(el).animationPlayState), 'paused');
    await receiptPage.clock.fastForward(5000);
    assert.ok(await receipt.isVisible(), 'Leave the message in place while reading');
    await receiptPage.mouse.move(1, 1);
    await receiptPage.waitForFunction(() => document.querySelector('.capture-countdown')?.style.animationPlayState === 'running');
    await receiptPage.clock.fastForward(5000);
    await receipt.waitFor({state:'detached'});
    await receiptPage.waitForFunction(() => window.panelFixture.frames.at(-1).feedbackHeight === 0);
    assert.ok(await capture.evaluate((button) => document.activeElement === button), 'Auto-hide keeps the command focus');
    await receiptPage.emulateMedia({reducedMotion:'reduce'});
    await capture.click();
    await receipt.waitFor();
    assert.equal(await countdown.isVisible(), false);
    assert.equal(await receipt.evaluate((el) => el.getAnimations({subtree:true}).length), 0);
    await receiptPage.clock.fastForward(5000);
    await receipt.waitFor({state:'detached'});
    await capture.click();
    await receipt.waitFor();
    await receiptPage.evaluate(() => { window.panelFixture.rejectNext = true; });
    const folder = receipt.getByRole('button', {name:'Open save folder'});
    const active = (locator) => locator.evaluate((element) => document.activeElement === element);
    await capture.focus();
    await receiptPage.keyboard.press('Tab');
    assert.ok(await active(folder), 'Tab reaches the saved-folder action');
    await receiptPage.keyboard.press('Enter');
    await receipt.getByRole('alert').waitFor();
    assert.equal(await countdown.count(), 0);
    assert.ok(await active(folder), 'A failed open keeps focus on the retry action');
    await receiptPage.mouse.move(1,1);
    await capture.focus();
    await receiptPage.clock.fastForward(5500);
    assert.ok(await receipt.isVisible(), 'A folder error stays available until dismissed or retried');
    await receiptPage.evaluate(() => { window.panelFixture.delayCommand = true; });
    await receiptPage.keyboard.press('Tab');
    await receiptPage.keyboard.press('Enter');
    await receiptPage.waitForFunction(() => !!window.panelFixture.releaseCommand);
    assert.ok(await active(folder), 'Keep focus while waiting for the folder');
    assert.equal(await folder.getAttribute('aria-disabled'), 'true');
    const pendingStyle = () => folder.evaluate((button) => {
      const style = getComputedStyle(button);
      return [style.opacity, style.outlineStyle, style.backgroundColor, style.borderTopColor, getComputedStyle(button.querySelector('svg')).strokeWidth];
    });
    const focused = await pendingStyle();
    assert.deepEqual(focused.slice(0, 2), ['1', 'solid'], 'Only the icon may dim while the button holds keyboard focus');
    await receiptPage.keyboard.down('Space');
    assert.deepEqual(await pendingStyle(), focused, 'Waiting for the folder must suppress a second press highlight');
    await receiptPage.keyboard.up('Space');
    await receiptPage.keyboard.press('Enter');
    assert.equal(await receiptPage.evaluate(() => window.panelFixture.requests.filter(r => r.command === 'open-folder').length), 2);
    await receiptPage.evaluate(() => {
      window.panelFixture.delayCommand = false;
      window.panelFixture.releaseCommand();
    });
    await receipt.waitFor({state:'detached'});
    assert.ok(await active(capture), 'A successful retry restores toolbar focus');
    await capture.click();
    await receipt.waitFor();
    await receiptPage.evaluate(() => { window.panelFixture.rejectNext = true; });
    await receiptPage.keyboard.press('Tab');
    await receiptPage.keyboard.press('Space');
    await receipt.getByRole('alert').waitFor();
    await receiptPage.keyboard.press('Tab');
    assert.ok(await active(receipt.locator('.receipt-close')), 'Tab reaches dismiss after refusal');
    await receiptPage.keyboard.press('Enter');
    await receipt.waitFor({state:'detached'});
    assert.ok(await active(capture), 'Dismiss restores toolbar focus');
    results.push({workflow:'receipt expiry, reading pause, folder failure and retry, frame release and reduced motion', passed:true});
  } finally { await receiptPage.close(); }

  const sessionPage = await browser.newPage({viewport:{width:560, height:680}, locale:'en-US'});
  try {
    sessionPage.setDefaultTimeout(5000);
    await sessionPage.goto(`http://127.0.0.1:${address.port}/tests/panel-frame-fixture.html`);
    const button = (name) => sessionPage.getByRole('button', {name, exact:true});
    const choose = (name) => sessionPage.getByRole('radio', {name, exact:true}).check();
    const options = button('Capture options');
    const details = sessionPage.locator('.capture-setup-summary summary');
    const duration = sessionPage.getByRole('spinbutton');
    const start = button('Start recording');
    await button('Take screenshot').waitFor();
    await sessionPage.evaluate(async () => {
      const {emit} = await import('/node_modules/@tauri-apps/api/event.js');
      const snapshot = await window.__TAURI_INTERNALS__.invoke('desktop_capture_snapshot');
      snapshot.revision++;
      snapshot.setup.targetLabel = 'Chromium · #1';
      await emit('desktop-capture-state',snapshot);
    });
    await options.click();
    await sessionPage.locator('.session-destination').filter({hasText:'Chromium · #1'}).waitFor();
    assert.equal(await details.evaluate(summary => summary.parentElement.open), false);
    await options.click();
    // The fixture replaces its URL with the panel route. Reopen its entry point to reset the profile.
    await sessionPage.goto(`http://127.0.0.1:${address.port}/tests/panel-frame-fixture.html`);
    await button('Video').click();
    const system = button('System audio');
    const mic = button('Microphone');
    const assertInputs = async (output, input) => {
      assert.equal(await system.getAttribute('aria-pressed'), String(output));
      assert.equal(await mic.getAttribute('aria-pressed'), String(input));
      await assertSingleRow(sessionPage.getByRole('toolbar'), 'audio sources');
    };
    await assertInputs(true,true);
    const cameraMenu = button('Choose camera');
    await cameraMenu.focus();
    await sessionPage.keyboard.press('ArrowDown');
    await sessionPage.getByRole('checkbox', {name:'HD Camera'}).check();
    assert.equal(await sessionPage.evaluate(() => window.panelFixture.requests.some(r => r.command === 'formats')),false);
    await button('Find modes').click();
    await sessionPage.getByRole('combobox',{name:'Mode'}).selectOption({index:1});
    const preview = sessionPage.getByRole('checkbox', {name:'Show preview'});
    await preview.check();
    await sessionPage.getByRole('checkbox', {name:/Studio Camera/}).check();
    await preview.check();
    await sessionPage.waitForFunction(() => window.panelFixture.requests.some(r => {
      const list = r.overrides?.video.additional;
      return list?.length === 2 && list[0].mode.width === 1280 && !list[0].preview && list[1].preview;
    }));
    await sessionPage.keyboard.press('Escape');
    assert.ok(await cameraMenu.evaluate(el => el === document.activeElement));
    const camera = button('Camera');
    await camera.click();
    assert.equal(await camera.getAttribute('aria-pressed'),'false');
    await camera.click();
    assert.equal(await camera.getAttribute('aria-pressed'),'true');
    await camera.click();
    await system.click();
    await assertInputs(false,true);
    await sessionPage.evaluate(() => { window.panelFixture.rejectNext = 'microphone-unavailable'; });
    await mic.click();
    await sessionPage.getByRole('alert').filter({hasText:'Microphone unavailable'}).waitFor();
    await assertInputs(false,true);
    await mic.click();
    await assertInputs(false,false);
    await options.click();
    await details.click();
    await choose('Ask');
    await sessionPage.waitForFunction(() => window.panelFixture.requests.some(
      r => r.command === 'configure' && r.overrides.video.audio === 'silent' && r.overrides.video.delivery === 'ask'));
    await sessionPage.screenshot({path:`${output}/capture-video-only.png`, ...still});
    await options.click();
    await button('Screenshot').click();
    await options.click();
    assert.ok(await sessionPage.getByRole('radio', {name:'Folder only'}).isChecked());
    await choose('Ask');
    await sessionPage.waitForFunction(() => window.panelFixture.requests.some(
      r => r.command === 'configure' && r.overrides.screenshotDelivery === 'ask' && r.overrides.video.delivery === 'ask'));
    await options.click();
    await button('Video').click();
    await options.click();
    if (!await sessionPage.getByRole('radio', {name:'Ask'}).isVisible()) await details.click();
    await choose('Folder only');
    await assertInputs(false,false);
    await details.click();
    await options.click();
    const microphoneMenu = button('Choose microphone');
    await sessionPage.evaluate(() => { window.panelFixture.noInputs = true; });
    await microphoneMenu.click();
    await sessionPage.getByText('No microphones available.', {exact:false}).waitFor();
    assert.equal(await sessionPage.getByRole('radio').count(), 0);
    await sessionPage.screenshot({path:`${output}/capture-no-microphones.png`, ...still});
    await sessionPage.evaluate(() => { window.panelFixture.noInputs = false; });
    await button('Refresh devices').click();
    await choose('USB Microphone');
    const level = sessionPage.getByRole('slider');
    await level.press('ArrowLeft');
    assert.equal(await level.inputValue(), '99');
    await button('Refresh devices').click();
    await sessionPage.getByRole('radio', {name:'USB Microphone', exact:true}).waitFor();
    assert.ok(await sessionPage.getByRole('radio', {name:'USB Microphone', exact:true}).isChecked());
    await sessionPage.screenshot({path:`${output}/capture-microphone.png`, ...still});
    await sessionPage.keyboard.press('Escape');
    await assertInputs(false,false);
    assert.ok(await microphoneMenu.evaluate(el => document.activeElement === el));
    await button('System audio settings').click();
    assert.equal(await level.inputValue(), '100');
    const levelWrites = () => sessionPage.evaluate(() => window.panelFixture.requests.filter(
      r => r.command === 'configure' && r.overrides.video.systemLevel).length);
    // Playwright's mouse has no cancellation command. Send the interrupted pen sequence to the same control.
    const pen = {pointerId:17, pointerType:'pen', isPrimary:true, button:0};
    await level.dispatchEvent('pointerdown', pen);
    await level.evaluate(input => {
      input.valueAsNumber = 53;
      input.dispatchEvent(new Event('input', {bubbles:true}));
    });
    assert.equal(await level.getAttribute('aria-valuetext'), '53%');
    await level.dispatchEvent('pointercancel', pen);
    assert.equal(await level.inputValue(), '100');
    assert.equal(await levelWrites(), 0, 'A cancelled drag must not save the preview');
    const track = await level.boundingBox();
    await sessionPage.mouse.move(track.x + track.width - 8, track.y + track.height / 2);
    await sessionPage.mouse.down();
    await sessionPage.mouse.move(track.x + track.width / 2, track.y + track.height / 2, {steps:12});
    assert.ok(Number(await level.inputValue()) < 75);
    assert.equal(await levelWrites(), 0, 'Dragging adjusts the preview locally');
    await sessionPage.mouse.move(track.x + track.width / 2, track.y + track.height + 16);
    await sessionPage.mouse.up();
    await sessionPage.waitForFunction(() => window.panelFixture.requests.some(
      r => r.command === 'configure' && r.overrides.video.systemLevel));
    assert.equal(await levelWrites(), 1);
    await level.press('End');
    await level.press('ArrowLeft');
    await sessionPage.screenshot({path:`${output}/capture-system-audio.png`, ...still});
    await sessionPage.keyboard.press('Escape');
    await system.click();
    await assertInputs(true,false);
    await options.click();
    await choose('Active window');
    const windowList = sessionPage.getByRole('listbox', {name:'Window to record'});
    await windowList.selectOption({label:'Player'});
    await sessionPage.waitForFunction(() => document.querySelector('.capture-source-label')?.textContent === 'Player');
    assert.match(await options.getAttribute('title'), /Player/);
    assert.ok(await sessionPage.getByRole('radio', {name:'Full HD 1920 × 1080'}).isDisabled());
    await sessionPage.screenshot({path:`${output}/capture-window-fixed.png`, ...still});
    const disabledSize = await sessionPage.locator('.window-presets .quality-option:has(input:disabled)').first().evaluate(el => Number(getComputedStyle(el).opacity));
    await sessionPage.evaluate(() => { window.panelFixture.holdWindows = true; });
    const refresh = button('Refresh windows');
    await refresh.click();
    await sessionPage.waitForFunction(() => !!window.panelFixture.releaseWindows);
    await sessionPage.screenshot({path:`${output}/capture-window-refresh.png`, ...still});
    const pending = await refresh.evaluate(el => el.getAttribute('aria-disabled') === 'true' && Number(getComputedStyle(el).opacity) < 1);
    assert.equal(await windowList.count(), 0);
    await sessionPage.getByText('Looking for window…').waitFor();
    const commands = () => sessionPage.evaluate(() => window.panelFixture.requests.length);
    const beforeRefresh = await commands();
    await choose('High');
    assert.equal(await commands(), beforeRefresh, 'Edits must wait for the pending Windows discovery call');
    await sessionPage.evaluate(() => { window.panelFixture.holdWindows = false; window.panelFixture.releaseWindows(); });
    await sessionPage.waitForFunction(() => window.panelFixture.requests.at(-1)?.overrides?.quality === 'high');
    await choose('Balanced');
    await sessionPage.evaluate(() => { window.panelFixture.failWindows = true; });
    await refresh.click();
    await sessionPage.getByText(/load windows/).waitFor();
    assert.equal(await windowList.count(), 0);
    assert.equal(await options.locator('.capture-source-label').textContent(), 'Player');
    await sessionPage.evaluate(() => { window.panelFixture.failWindows = false; });
    await refresh.click();
    await windowList.getByRole('option', {name:'Player', selected:true}).waitFor();
    await sessionPage.keyboard.press('Escape');
    await sessionPage.evaluate(() => {
      window.panelFixture.missingPlayer = true;
      window.panelFixture.rejectNext = 'window-lost';
    });
    await start.click();
    const recoverWindow = button('Choose window');
    await recoverWindow.waitFor();
    await sessionPage.screenshot({path:`${output}/capture-window-lost.png`, ...still});
    const beforeRecovery = await commands();
    await recoverWindow.focus();
    await recoverWindow.press('Enter');
    await windowList.getByRole('option', {name:'Window unavailable', selected:true}).waitFor();
    assert.equal(await sessionPage.locator('.window-add').count(), 0);
    assert.equal(await commands(), beforeRecovery, 'A lost window must not be replaced or start a recording implicitly');
    await sessionPage.screenshot({path:`${output}/capture-window-recovery.png`, ...still});
    await windowList.press('End');
    await windowList.getByRole('option', {name:'Sniptale Studio — Chromium', selected:true}).waitFor();
    await sessionPage.evaluate(() => { window.panelFixture.missingPlayer = false; });
    await choose('Full HD 1920 × 1080');
    await sessionPage.keyboard.press('Escape');
    await options.press('ArrowDown');
    await sessionPage.getByRole('radio', {name:'Full HD 1920 × 1080'}).waitFor();
    assert.ok(await sessionPage.getByRole('radio', {name:'Full HD 1920 × 1080'}).isChecked());
    await assertSingleRow(sessionPage.getByRole('toolbar'), 'window presets');
    results.push({workflow:'choose a window, preserve edits during discovery and select a replacement after a lost target', passed:true});
    await sessionPage.screenshot({path:`${output}/capture-window-size.png`, ...still});
    await button('Custom frame size').click();
    await sessionPage.getByRole('spinbutton',{name:'Width in pixels'}).fill('1131');
    assert.ok(await button('Apply frame size').isDisabled());
    await sessionPage.screenshot({path:`${output}/capture-window-invalid.png`, ...still});
    const invalid = await sessionPage.getByRole('spinbutton',{name:'Width in pixels'}).evaluate(el =>
      el.getAttribute('aria-invalid') === 'true' && document.getElementById(el.getAttribute('aria-describedby'))?.role === 'alert');
    assert.notEqual(await sessionPage.getByRole('spinbutton',{name:'Height in pixels'}).getAttribute('aria-invalid'), 'true');
    await sessionPage.getByRole('spinbutton',{name:'Width in pixels'}).fill('1132');
    await button('Apply frame size').click();
    await sessionPage.waitForFunction(() => window.panelFixture.requests.some(
      r => r.command === 'configure' && r.overrides.video.window?.size.width === 1132));
    const custom = button('Custom frame size');
    await sessionPage.mouse.move(1,1);
    await custom.evaluate(async el => { await Promise.all(el.getAnimations().map(anim => anim.finished)); });
    const marked = await custom.evaluate(el => el.getAttribute('aria-pressed') === 'true' && getComputedStyle(el).borderColor !== 'rgba(0, 0, 0, 0)');
    await sessionPage.emulateMedia({forcedColors:'active'});
    await sessionPage.screenshot({path:`${output}/capture-window-custom-contrast.png`, ...still});
    const contrast = await custom.evaluate(el => getComputedStyle(el).outlineStyle === 'solid');
    await sessionPage.emulateMedia({forcedColors:'none'});
    assert.deepEqual({disabled:disabledSize < 1, pending, invalid, marked, contrast},
      {disabled:true, pending:true, invalid:true, marked:true, contrast:true}, 'Window size states must be distinguishable');
    await choose('Region');
    await assertInputs(true,false);
    await choose('\u206824\u2069 fps');
    await choose('High');
    const compactMenu = await sessionPage.locator('.parameter-surface').boundingBox();
    assert.match(await details.innerText(), /Advanced settings/);
    await details.click();
    const expandedMenu = sessionPage.locator('.parameter-surface');
    await expandedMenu.getByText('Changes apply until you restart Sniptale.').waitFor();
    assert.equal((await expandedMenu.boundingBox()).y, compactMenu.y, 'Expanded options remain anchored to the toolbar');
    assert.ok(await expandedMenu.evaluate(el => el.scrollHeight === el.clientHeight && el.scrollTop === 0),
      'With enough desktop space the expanded options keep the first row visible without a scrollbar');
    await duration.fill('43201');
    assert.ok(await start.isDisabled());
    assert.equal(await sessionPage.evaluate(() => window.panelFixture.requests.some(
      r => r.command === 'configure' && r.overrides.video.maxDurationSeconds === 43201)), false);
    await duration.fill('9');
    await sessionPage.getByRole('checkbox', {name:'Show cursor'}).uncheck();
    await sessionPage.getByRole('checkbox', {name:'Collect cursor and click data'}).check();
    await choose('Ask');
    await sessionPage.screenshot({path:`${output}/capture-session.png`, ...still});
    await options.click();
    await sessionPage.evaluate(() => { window.panelFixture.rejectNext = true; });
    await start.click();
    await sessionPage.getByRole('alert').waitFor();
    await start.click();
    await button('Pause').waitFor();
    await sessionPage.locator('[data-action=stop]').click();
    await start.waitFor();
    await start.click();
    await button('Pause').waitFor();
    const requests = await sessionPage.evaluate(() => window.panelFixture.requests.filter((r) => r.command === 'start').map((r) => r.options));
    const expected = {kind:'video', target:'region', quality:'high', session:{
      fps:'fps24', cursor:false, delivery:'ask', audio:'system', collectPointerEvents:true, maxDurationSeconds:9,
      microphone:{device:Array(32).fill(1)}, microphoneLevel:99, systemLevel:99,
    }};
    assert.equal(requests[0].target, 'window');
    assert.deepEqual(requests[0].session.window.key, Array(32).fill(6));
    assert.deepEqual(requests.slice(1), [expected, expected, expected], 'Refusal and completion preserve the panel draft');
    await sessionPage.locator('[data-action=stop]').click();
    await start.waitFor();
    await options.click();
    await details.click();
    await button('Restore defaults').click();
    assert.equal(await duration.inputValue(), '3600');
    assert.ok(await sessionPage.getByRole('radio', {name:'\u206830\u2069 fps', exact:true}).isChecked());
    assert.ok(await sessionPage.getByRole('radio', {name:'Balanced', exact:true}).isChecked());
    await assertInputs(true,true);
    assert.equal(await sessionPage.locator('.session-dot').count(), 0);
    await options.click();
    // At 150% the middle of a 1040-pixel work area has about 324 CSS pixels on each side.
    await sessionPage.setViewportSize({width:532, height:382});
    await options.click();
    await sessionPage.locator('[data-short-menu="true"] summary').waitFor();
    const shortAnchor = await expandedMenu.boundingBox();
    await details.click();
    assert.equal((await expandedMenu.boundingBox()).y, shortAnchor.y);
    assert.ok(await expandedMenu.evaluate(el => el.scrollHeight === el.clientHeight && el.scrollWidth === el.clientWidth),
      'The short layout fits the complete choices without a scrollbar');
    await sessionPage.screenshot({path:`${output}/capture-short-options.png`, ...still});
    await sessionPage.evaluate(() => { window.panelFixture.rejectNext = true; });
    await sessionPage.getByRole('radio', {name:'High', exact:true}).click();
    await sessionPage.getByRole('alert').waitFor();
    assert.ok(await sessionPage.getByRole('radio', {name:'Balanced', exact:true}).isChecked());
    await sessionPage.evaluate(() => { window.panelFixture.delayCommand = true; });
    await choose('High');
    await duration.fill('33');
    await choose('Ask');
    await sessionPage.waitForFunction(() => !!window.panelFixture.releaseCommand);
    await options.click();
    await sessionPage.locator('.close-button').click();
    assert.equal(await sessionPage.evaluate(() => window.panelFixture.closed), false);
    await sessionPage.evaluate(() => { window.panelFixture.delayCommand = false; window.panelFixture.releaseCommand(); });
    await sessionPage.waitForFunction(() => window.panelFixture.closed);
    assert.deepEqual(await sessionPage.evaluate(() => window.panelFixture.requests.at(-1).overrides),
      {quality:'high', screenshotDelivery:'ask', video:{maxDurationSeconds:33, delivery:'ask'}},
      'Closing waits for the complete choice and resetting video preserves screenshot delivery');
    results.push({workflow:'toolbar session overrides, limits, refusal, repeat, and reset', passed:true});
  } finally { await sessionPage.close(); }

  const accessibleContext = await browser.newContext({
    viewport: {width: 480, height: 680}, colorScheme: 'dark', locale: 'ru-RU', reducedMotion: 'reduce', forcedColors: 'active',
  });
  try {
    const page = await accessibleContext.newPage();
    await page.goto(base);
    const options = page.getByRole('toolbar').locator('.menu-trigger:enabled');
    await options.focus();
    assert.ok(await options.evaluate(element => element === document.activeElement));
    await page.keyboard.press('Enter');
    const popup = page.getByRole('dialog');
    await popup.waitFor();
    assert.equal(await popup.evaluate((element) => getComputedStyle(element).animationName), 'none');
    const selected = page.getByRole('toolbar').locator('[aria-pressed="true"]');
    assert.equal(await selected.evaluate((element) => getComputedStyle(element).outlineStyle), 'solid');
    await page.screenshot({path:`${output}/toolbar-forced-colors-reduced-motion.png`, fullPage:true});
    await page.keyboard.press('Escape');
    assert.ok(await options.evaluate((element) => document.activeElement === element));

    await page.goto(base.replace('/sandbox', '/settings?preview=1&text=expanded-rtl'));
    const navigation = page.getByRole('navigation');
    await navigation.getByRole('button').nth(4).click();
    const panel = page.locator('.settings-section-content');
    assert.equal(await panel.evaluate((element) => getComputedStyle(element).direction), 'rtl');
    assert.equal(await panel.evaluate((element) => getComputedStyle(element).animationName), 'none');
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'Expanded RTL settings must fit horizontally');
    await page.screenshot({path:`${output}/settings-expanded-rtl-forced-colors.png`, fullPage:true});
    const shortcuts = panel.locator('.shortcut-field');
    await shortcuts.first().focus();
    for (let index = 1; index < await shortcuts.count(); index++) {
      await page.keyboard.press('Tab');
      assert.ok(await shortcuts.nth(index).evaluate((element) => {
        const {x, y, width, height} = element.getBoundingClientRect();
        return element === document.activeElement && element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
      }), 'The action bar must keep the focused shortcut visible');
    }
    results.push({workflow:'reduced-motion popup and section, forced-colors selection, expanded RTL settings fit and keyboard reach', passed:true});
    await page.goto(base.replace('/sandbox','/dialog?preview=1&expanded=1'));
    await page.evaluate(() => { document.documentElement.dir = 'rtl'; });
    await page.setViewportSize({width:320, height:420});
    const dialog = page.getByRole('dialog');
    await dialog.locator('footer').waitFor();
    assert.equal(await dialog.evaluate(el => getComputedStyle(el).animationName), 'none');
    assert.ok(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth));
    assert.equal(await dialog.locator('bdi').last().evaluate(el => el.textContent.length), 256);
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.ok(await dialog.locator('button').first().evaluate(el => document.activeElement === el));
    await page.keyboard.press('Shift+Tab');
    assert.ok(await dialog.locator('button').last().evaluate(el => document.activeElement === el));
    assert.ok(await dialog.evaluate(el => {
      const bounds = el.getBoundingClientRect();
      const rows = el.querySelector('.dialog-details');
      return el.querySelector('h1').getBoundingClientRect().top >= bounds.top &&
        el.querySelector('footer').getBoundingClientRect().bottom <= bounds.bottom &&
        rows.clientHeight < rows.scrollHeight && rows.scrollWidth <= rows.clientWidth;
    }), 'Long launcher labels must leave the question and actions visible');
    await page.screenshot({path:`${output}/dialog-contrast-rtl.png`, omitBackground:true});
  } finally { await accessibleContext.close(); }


  for (const locale of ['en-US', 'ru-RU']) for (const theme of ['light', 'dark']) {
    const context = await browser.newContext({viewport:{width:460, height:480}, colorScheme:theme, locale});
    try {
      for (const kind of ['connection', 'destination', 'discard-recording', 'quit-recording', 'export-job', 'restore-export', 'discard-export']) {
        const page = await context.newPage();
        await page.goto(base.replace('/sandbox', `/dialog?preview=1&kind=${kind}`));
        const prompt = page.getByRole('dialog');
        await prompt.waitFor();
        const buttons = prompt.getByRole('button');
        await page.waitForFunction(() => document.activeElement?.tagName === 'BUTTON');
        assert.equal(await page.locator('html').getAttribute('data-prompt-choice'), null, 'Prompt must never approve on opening');
        assert.ok(await prompt.locator('footer button').first().evaluate((button) => button === document.activeElement), 'Default focus must be the safe action');
        assert.ok(await prompt.evaluate(el => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth), 'A regular prompt fits the native window');
        assert.equal(await prompt.locator('footer .destructive').count(), kind.startsWith('discard-') ? 1 : 0);
        await page.screenshot({path:`${output}/dialog-${kind}-${locale}-${theme}.png`, omitBackground:true, animations:'disabled'});
        await page.keyboard.press('Tab');
        await page.keyboard.press('Escape');
        await page.waitForFunction(() => document.documentElement.dataset.promptChoice === '0');
        assert.ok(await buttons.first().isDisabled(), 'Completed prompt cannot submit a second response');
        assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'Dialog must not overflow horizontally');
        await page.close();
      }
      const choice = await context.newPage();
      for (const saved of [false, true]) {
        await choice.goto(base.replace('/sandbox', '/dialog?preview=1&kind=destination'+(saved ? '&saved=1' : '')));
        const actions = choice.locator('.dialog-destinations button');
        await actions.first().waitFor();
        assert.equal(await actions.count(), saved ? 3 : 2);
        if (saved) await choice.screenshot({path:`${output}/dialog-saved-${locale}-${theme}.png`, omitBackground:true, animations:'disabled'});
        await actions.first().click();
        assert.equal(await choice.locator('html').getAttribute('data-prompt-choice'), saved ? '1' : '2');
      }
      await choice.goto(base.replace('/sandbox','/dialog?preview=1&kind=destination&empty=1'));
      await choice.getByRole('dialog').locator('footer').waitFor();
      assert.equal(await choice.locator('.dialog-destinations button').count(), 0);
      await choice.keyboard.press('Escape');
      await choice.waitForFunction(() => document.documentElement.dataset.promptChoice === '0');
      await choice.goto(base.replace('/sandbox','/dialog?preview=1&kind=discard-recording'));
      await choice.getByRole('dialog').locator('footer .destructive').click();
      await choice.waitForFunction(() => document.documentElement.dataset.promptChoice === '1');
      await choice.close();
      const failure = await context.newPage();
      for (const reason of ['failure', 'expired']) {
        await failure.goto(base.replace('/sandbox',`/dialog?preview=1&${reason}=1`));
        if (reason === 'expired') await failure.getByRole('dialog').locator('footer .primary-button').click();
        await failure.getByRole('alert').waitFor();
        const close = failure.getByRole('dialog').getByRole('button');
        assert.equal(await close.count(), 1);
        assert.equal(await close.textContent(), locale === 'ru-RU' ? 'Закрыть' : 'Close');
        assert.ok(await close.evaluate(el => el === document.activeElement));
        assert.equal(await failure.locator('html').getAttribute('data-prompt-choice'), null);
        assert.equal(await failure.getByRole('heading', {name:/Allow this browser connection|Разрешить подключение/}).count(), 0);
        if (reason === 'failure') {
          await failure.screenshot({path:`${output}/dialog-failed-${locale}-${theme}.png`, omitBackground:true, animations:'disabled'});
          await failure.keyboard.press('Escape');
        } else await close.click();
        await failure.waitForFunction(() => document.documentElement.dataset.promptChoice === '0');
      }
      await failure.close();
      const expanded = await context.newPage();
      await expanded.goto(base.replace('/sandbox', '/dialog?preview=1&kind=destination&expanded=1'));
      const destinations = expanded.locator('.dialog-destinations');
      await destinations.getByRole('button').last().scrollIntoViewIfNeeded();
      assert.ok(await destinations.evaluate((element) => element.scrollHeight > element.clientHeight), 'Large destination lists must scroll');
      assert.ok(await expanded.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'Expanded destinations must wrap');
      await expanded.screenshot({path:`${output}/dialog-expanded-${locale}-${theme}.png`, omitBackground:true});
      await destinations.getByRole('button').last().click();
      await expanded.waitForFunction(() => document.documentElement.dataset.promptChoice === '17');
      await expanded.close();
    } finally { await context.close(); }
    results.push({workflow:`shared application dialogs, safe focus, Escape, single reply and localized layout (${locale}, ${theme})`, passed:true});
  }

  await resultPresentation(browser, base, output);
  results.push({workflow:'first native appearance, busy preview, failed decode and keyboard retry', passed:true});
  const resultContext = await browser.newContext({viewport:{width:420, height:248}, colorScheme:'dark', locale:'en-US'});
  try {
    const page = await resultContext.newPage();
    await page.goto(base.replace('/sandbox', '/result'));
    await page.getByRole('img', {name:'Screenshot preview'}).waitFor();
    assert.ok(await page.evaluate(() => document.images[0].naturalWidth > 0));
    await page.getByRole('button', {name:'Copy image'}).focus();
    await page.keyboard.press('Control+c');
    await page.getByText('Image copied', {exact:true}).waitFor();
    await page.getByRole('button', {name:'Save to library'}).click();
    await page.getByText(/Waiting for confirmation/).waitFor();
    await page.getByRole('button', {name:'Copy image'}).click();
    await page.getByText('Image copied', {exact:true}).waitFor();
    assert.ok(await page.getByText(/Waiting for confirmation/).isVisible());
    assert.ok(await page.getByRole('button', {name:'Open in editor'}).isDisabled());
    assert.ok(await page.evaluate(() => document.querySelector('.capture-result-footer').getBoundingClientRect().bottom <= innerHeight));
    await page.screenshot({path:`${output}/capture-result-dark.png`, fullPage:true});
    await page.getByRole('button', {name:'Next screenshot'}).click();
    await page.getByRole('button', {name:'Open in editor'}).click();
    await page.getByText(/Waiting for confirmation/).waitFor();
    assert.ok(await page.getByRole('button', {name:'Save to library'}).isDisabled());
    await page.keyboard.press('Escape');
    await page.getByRole('button', {name:'Capture results'}).click();
    assert.ok(await page.getByRole('button', {name:'Save PNG'}).isDisabled());
    await page.reload();
    await page.getByRole('button', {name:'Save PNG'}).click();
    await page.getByText('PNG saved', {exact:true}).waitFor();
    const remaining = page.locator('.capture-result-empty').getByRole('button', {name:'Next screenshot'});
    await remaining.waitFor();
    assert.ok(await page.locator('footer').getByRole('button', {name:'Keep for later'}).isVisible());
    await page.screenshot({path:`${output}/capture-result-saved.png`, ...still});
    await remaining.click();
    await page.getByRole('button', {name:'Enlarge preview'}).first().click();
    assert.equal(await page.locator('.capture-result-window').getAttribute('data-expanded'), 'true');
    await page.setViewportSize({width:680, height:610});
    assert.ok(await page.locator('.capture-result-window').evaluate((card) =>
      card.scrollWidth <= card.clientWidth && card.scrollHeight <= card.clientHeight));
    assert.ok(await page.locator('.capture-result-browser-group').evaluate(group => {
      const more = group.querySelector('.capture-result-library button:last-child');
      return group.children.length === getComputedStyle(group).gridTemplateColumns.split(' ').length &&
        getComputedStyle(more).paddingInlineStart === '0px';
    }), 'An expanded image uses all available columns and leaves space for the editor icon');
    await page.screenshot({path:`${output}/capture-result-expanded.png`, ...still});
    await page.getByRole('button', {name:'Save PNG'}).click();
    await page.locator('.capture-result-window').waitFor({state:'detached'});
    await page.setViewportSize({width:420, height:248});
    await page.goto(base.replace('/sandbox', '/result?browser=batch'));
    const allScreenshots = page.getByRole('button', {name:/Send all .*2/});
    await allScreenshots.waitFor();
    await page.getByRole('img', {name:'Screenshot preview'}).waitFor();
    assert.ok(await page.locator('.capture-result-window').evaluate(card =>
      card.scrollHeight <= card.clientHeight && card.scrollWidth <= card.clientWidth));
    await page.screenshot({path:`${output}/capture-result-batch.png`, ...still});
    await allScreenshots.focus();
    await page.keyboard.press('Enter');
    await page.getByText(/Waiting for confirmation/).waitFor();
    assert.equal(await page.locator('body').getAttribute('data-batch-count'), '2');
    assert.equal(await allScreenshots.count(), 0);
    await page.evaluate(() => window.dispatchEvent(new Event('fixture-ack')));
    await page.locator('.capture-result-window').waitFor({state:'detached'});
    await page.goto(base.replace('/sandbox', '/result?browser=partial-batch'));
    await allScreenshots.click();
    await page.getByRole('alert').filter({hasText:'Some screenshots could not be sent'}).waitFor();
    assert.ok(await page.getByRole('alert').evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    await page.getByRole('button', {name:'Next screenshot'}).click();
    assert.equal(await allScreenshots.count(), 0);
    await page.getByRole('button', {name:'Save to library'}).click();
    await page.getByText(/Waiting for confirmation/).waitFor();
    await page.goto(base.replace('/sandbox', '/result?browser=closing'));
    const immediate = page.getByRole('button', {name:'Save to library'});
    await immediate.click();
    await page.locator('.capture-result-pagination').waitFor({state:'detached'});
    await immediate.click();
    await page.locator('body[data-close-attempts="2"]').waitFor({state:'attached'});
    await immediate.waitFor();
    assert.equal(await page.getByRole('alert').count(), 0);
    await immediate.click();
    await page.locator('.capture-result-window').waitFor({state:'detached'});
    assert.equal(await page.locator('body').getAttribute('data-close-attempts'), '3');
    await page.goto(base.replace('/sandbox', '/result?browser=queue'));
    await page.locator('body[data-subscription="pending"]').waitFor();
    assert.equal(await page.locator('body').getAttribute('data-requests'), null);
    await page.evaluate(() => window.dispatchEvent(new Event('fixture-subscribe')));
    await page.getByRole('img', {name:'Screenshot preview'}).waitFor();
    assert.equal(await page.locator('body').getAttribute('data-requests'), '1');
    const next = page.getByRole('button', {name:'Next screenshot'});
    for (let i=1; i<32; i++) await next.click();
    assert.ok(await next.isDisabled());
    await page.evaluate(() => window.dispatchEvent(new Event('fixture-capture')));
    await page.locator('.capture-result-empty').waitFor();
    assert.equal(await page.locator('.capture-result-actions').count(), 0);
    await next.click();
    await page.getByRole('img', {name:'Screenshot preview'}).waitFor();
    assert.ok(await page.getByRole('button', {name:'Copy image'}).isEnabled());
    await page.goto(base.replace('/sandbox', '/result?browser=profiles'));
    const target = page.locator('.capture-result-target');
    assert.equal(await target.inputValue(), '');
    assert.ok(await page.getByRole('button', {name:'Save to library'}).isDisabled());
    await page.screenshot({path:`${output}/capture-result-profiles.png`, ...still});
    await target.selectOption({label:'Edge · Work'});
    await page.getByRole('button', {name:'Next screenshot'}).click();
    assert.equal(await target.inputValue(), '');
    await target.selectOption({label:'Edge · Work'});
    await page.evaluate(() => window.dispatchEvent(new Event('fixture-profile-removed')));
    await page.waitForFunction(() => document.querySelector('.capture-result-target')?.value === '');
    assert.ok(await page.getByRole('button', {name:'Open in editor'}).isDisabled());
    await page.goto(base.replace('/sandbox', '/result?browser=copy-failure'));
    const copy = page.getByRole('button', {name:'Copy image'});
    await copy.click();
    await page.getByText('Could not copy image. Try copying again.').waitFor();
    await copy.click();
    await page.getByText('Image copied',{exact:true}).waitFor();
    await page.goto(base.replace('/sandbox', '/result?browser=rejected'));
    await copy.click();
    await page.getByText('Image copied',{exact:true}).waitFor();
    assert.ok(await page.getByText(/browser did not accept/i).isVisible());
    await page.goto(base.replace('/sandbox', '/result?browser=none'));
    await page.getByText('Browser profile unavailable', {exact:true}).waitFor();
    assert.equal(await page.getByRole('button', {name:'Open in editor'}).count(), 0);
    assert.equal(await page.getByRole('button', {name:'Save to library'}).count(), 0);
    assert.ok(await page.getByRole('button', {name:'Save PNG'}).isEnabled());
    await page.screenshot({path:`${output}/capture-result-no-browser.png`, ...still});
    for (const mode of ['recovery', 'mixed']) {
      await page.goto(base.replace('/sandbox', `/result?browser=${mode}`));
      const toggle = page.locator('.capture-recovery-toggle');
      if (mode === 'mixed') {
        await page.locator('.capture-result-preview img').waitFor();
        await toggle.click();
        await page.locator('.capture-recovery-warning').waitFor();
      }
      const list = page.locator('.capture-result-recovery');
      await list.waitFor();
      assert.equal(await list.locator('.capture-recovery-item').count(), 2);
      assert.equal(await page.locator('body').getAttribute('data-recoveries'), null);
      await page.keyboard.press('Control+c');
      await page.keyboard.press('Control+s');
      assert.equal(await page.locator('body').getAttribute('data-review-action'), null);
      const retry = list.locator('[data-kind=recording] button');
      assert.ok(await list.locator('[data-kind=screenshot] button').isDisabled());
      await page.screenshot({path:`${output}/capture-result-${mode}.png`, fullPage:true});
      await retry.click();
      if (mode === 'mixed') {
        await page.getByText('Could not request recovery. Refresh and retry.', {exact:true}).waitFor();
      } else {
        await page.getByText('Request accepted', {exact:true}).waitFor();
        assert.ok(await retry.isDisabled());
      }
      const requests = Number(await page.locator('body').getAttribute('data-requests'));
      await list.locator('.capture-recovery-refresh').click();
      await page.waitForFunction((previous) => Number(document.body.dataset.requests) > previous, requests);
      assert.equal(await page.locator('body').getAttribute('data-recoveries'), '1');
      assert.equal(await page.locator('body').getAttribute('data-recovered'), 'recording');
      if (mode === 'mixed') {
        await toggle.click();
        await page.locator('.capture-result-preview img').waitFor();
      }
    }
    await page.goto(base.replace('/sandbox','/result?browser=set'));
    const recording = page.locator('.result-set');
    await recording.waitFor();
    const counts = await recording.locator('.result-set-summary span').allTextContents();
    assert.deepEqual(counts.map((text) => text.replace(/[\u2068\u2069]/g, '')), ['Windows · 2', 'Cameras · 1']);
    const sendSet = recording.getByRole('button', {name:'Send all to library'});
    assert.ok(await sendSet.isDisabled());
    await recording.locator('select').selectOption({label:'Edge · Work'});
    await recording.getByRole('checkbox', {name:'Open in editor'}).check();
    await page.keyboard.press('Control+s');
    assert.equal(await page.locator('body').getAttribute('data-set-action'), null);
    await page.screenshot({path:output + '/capture-result-set.png', ...still});
    await sendSet.click();
    await recording.getByText('Edge · Work', {exact:true}).waitFor();
    assert.equal(await page.locator('body').getAttribute('data-edit-set'), 'true');
    assert.equal(await recording.locator('select').count(), 0);
    await page.screenshot({path:output + '/capture-result-set-pending.png', ...still});
    await recording.getByRole('button',{name:'Withdraw transfer'}).click();
    await sendSet.waitFor();
    assert.ok(await sendSet.isDisabled());
    assert.equal(await page.locator('body').getAttribute('data-set-action'), 'withdraw-set');
    for (const suffix of ['', '-offline', '-incomplete']) {
      if (suffix) await page.goto(base.replace('/sandbox','/result?browser=set' + suffix));
      const keep = recording.getByRole('button',{name:'Keep in folder'});
      await keep.waitFor();
      if (suffix) assert.equal(await sendSet.count(), 0);
      await keep.click();
      await recording.waitFor({state:'detached'});
      assert.equal(await page.locator('body').getAttribute('data-set-action'), 'keep-set');
    }
    await page.goto(base.replace('/sandbox','/result?browser=set-history'));
    await recording.getByText('Videos saved to the library').waitFor();
    assert.equal(await sendSet.count(), 0);
    await recording.getByRole('button',{name:'Stop sending history'}).click();
    await recording.waitFor({state:'detached'});
    assert.equal(await page.locator('body').getAttribute('data-set-action'), 'withdraw-set');
    results.push({workflow:'review a set, choose the recipient, withdraw and keep files offline', passed:true});
    results.push({workflow:'individual MP4 recovery, rejected request, partial results and read-only refresh', passed:true});
  } finally { await resultContext.close(); }
  for (const [locale, theme] of [['ru-RU','light'], ['en-US','light']]) {
    const context = await browser.newContext({viewport:{width:420, height:248}, colorScheme:theme, locale});
    try {
      const page = await context.newPage();
      await page.goto(base.replace('/sandbox', locale === 'ru-RU' ? '/result?browser=long' : '/result'));
      await page.locator('.capture-result-preview img').waitFor();
      assert.ok(await page.locator('.capture-result-window').evaluate((card) =>
        card.scrollWidth <= card.clientWidth && card.scrollHeight <= card.clientHeight && card.querySelector('footer').getBoundingClientRect().bottom <= innerHeight));
      await page.screenshot({path:`${output}/capture-result-${locale}-${theme}.png`, ...still});
      if (locale === 'ru-RU') {
        await page.goto(base.replace('/sandbox','/result?browser=set'));
        const group = page.locator('.result-set');
        await group.locator('select').selectOption({label:'Chrome · Personal'});
        await page.screenshot({path:output + '/capture-result-set-ru.png', ...still});
        assert.ok(await group.evaluate(el => el.scrollWidth <= el.clientWidth));
        for (const mode of ['recovery', 'mixed']) {
          await page.goto(base.replace('/sandbox', `/result?browser=${mode}`));
          if (mode === 'mixed') await page.locator('.capture-recovery-toggle').click();
          const rows = page.locator('.capture-recovery-item');
          await rows.last().waitFor();
          assert.equal(await rows.count(), 2);
          assert.ok(await page.locator('.capture-recovery-scroll').evaluate((list) => list.scrollWidth <= list.clientWidth));
          await page.screenshot({path:`${output}/capture-result-${mode}-${locale}-${theme}.png`, ...still});
          await rows.last().scrollIntoViewIfNeeded();
          // The scroll offset is rounded to a whole CSS pixel. Row bounds can be fractional.
          assert.ok(await rows.last().evaluate((row) =>
            row.getBoundingClientRect().bottom <= row.closest('.capture-recovery-scroll').getBoundingClientRect().bottom + 1));
        }
      }
    } finally { await context.close(); }
  }
  results.push({workflow:'pending screenshot preview, copy, exclusive browser intents, close/reopen, PNG, expanded and localized layouts', passed:true});
}

async function checkEngine(engine, address) {
  const output = root + engine.name();
  const results = [];
  await mkdir(output, { recursive:true });
  let browser;
  let passed = false;
  try {
    browser = await engine.launch({ headless:true });
    await checkApplication(browser, address, output, results);
    passed = true;
  } finally {
    await browser?.close();
    await writeFile(`${output}/result.json`, JSON.stringify({engine:engine.name(), passed, results}, null, 2));
  }
  console.log(engine.name(), JSON.stringify(results, null, 2));
}

try {
  await server.listen();
  const address = server.httpServer.address();
  assert.ok(address && typeof address !== 'string');
  const failures = [];
  for (const engine of [chromium, webkit]) {
    try { await checkEngine(engine, address); }
    catch (error) { failures.push(new Error(engine.name(), {cause:error})); }
  }
  if (failures.length) throw new AggregateError(failures, 'Desktop browser proof failed');
} finally { await server.close(); }
