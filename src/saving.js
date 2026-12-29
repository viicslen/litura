// Runs in a world of its own: the page sees neither this script nor `lituraTell`.
(() => {
  const inputs = (root = document) => [...root.querySelectorAll('*')].flatMap(element =>
    [...(element instanceof HTMLInputElement ? [element] : []), ...(element.shadowRoot ? inputs(element.shadowRoot) : [])]);
  const visible = field => field.isConnected && field.offsetWidth > 4 && field.offsetHeight > 4
    && field.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  const words = field => [field.name, field.id, field.placeholder, field.ariaLabel].join(' ');
  const isCode = field => /one-time-code|cc-/.test(field.autocomplete) || (field.maxLength > 0 && field.maxLength < 5)
    || /one.?time|\botp|totp|cvv|cvc|csc|card|\bpin\b|security.?code|verif/i.test(words(field));
  // “Show password” buttons turn a password field into a text field.
  const known = globalThis.lituraKnown ??= new Set();
  const isPassword = field => (field.type === 'password' || known.has(field)) && !isCode(field);
  const isName = field => /^(text|email|tel)$/.test(field.type) && !known.has(field) && !isCode(field);
  const isLikelyName = field => isName(field) && (field.type === 'email' || /username|email/.test(field.autocomplete)
    || /user|login|e-?mail|account/i.test(words(field)));
  const asks = () => inputs().some(field => isPassword(field) && visible(field));
  if (globalThis.lituraWatches) return asks();
  globalThis.lituraWatches = true;

  const tell = (kind, name = '', password = '') => lituraTell(JSON.stringify({ origin, kind, name, password }));
  let timer;
  const waitUntilGone = fields => {
    clearInterval(timer);
    let ticks = 0, away = 0;
    timer = setInterval(() => {
      away = asks() || fields.some(visible) ? 0 : away + 1;
      if (away === 4) tell('gone');
      if (away === 4 || ++ticks === 80) clearInterval(timer);
    }, 250);
  };
  const sent = () => {
    const all = inputs();
    for (const field of all) if (field.type === 'password') known.add(field);
    const passwords = all.filter(field => isPassword(field) && visible(field) && field.value);
    if (!passwords.length) {
      const name = all.find(field => isLikelyName(field) && visible(field) && field.value);
      if (name) tell('name', name.value);
      return;
    }
    const [first] = passwords, values = passwords.map(field => field.value);
    // A new password is asked for twice, maybe after the old one.
    const password = values.find((value, index) => values.indexOf(value) !== index)
      ?? (passwords.find(field => field.autocomplete === 'new-password') ?? first).value;
    const names = all.slice(0, all.indexOf(first)).filter(field => isName(field) && field.value && field.form === first.form);
    tell('sent', (names.findLast(isLikelyName) ?? names.at(-1))?.value, password);
    waitUntilGone(passwords);
  };
  const buttons = 'button, [role=button], input[type=submit], input[type=button], input[type=image]';
  addEventListener('click', event => {
    if (event.isTrusted && event.composedPath().some(element => element instanceof Element && element.matches(buttons))) sent();
  }, true);
  addEventListener('keydown', event => { if (event.isTrusted && event.key === 'Enter' && !event.isComposing) sent(); }, true);
  addEventListener('submit', event => { if (event.isTrusted) sent(); }, true);
  addEventListener('focusin', event => {
    const field = event.composedPath()[0];
    if (field instanceof HTMLInputElement && field.type === 'password') known.add(field);
  }, true);
  for (const field of inputs()) if (field.type === 'password') known.add(field);
  return asks();
})()
