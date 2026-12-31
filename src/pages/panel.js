// For the parts of the interface: the tab list, the top bar and the web apps.
const still = matchMedia('(prefers-reduced-motion: reduce)');
const svg = path => {
  const element = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  element.setAttribute('viewBox', '0 0 16 16');
  element.appendChild(document.createElementNS(element.namespaceURI, 'path')).setAttribute('d', path);
  return element;
};
const image = png => Object.assign(new Image(), { src: 'data:image/png;base64,' + png, alt: '', draggable: false });
const setColors = ([back, ink, selected, accent]) =>
  Object.entries({ back, ink, selected, accent }).forEach(([name, color]) => document.body.style.setProperty('--' + name, color));

// Otherwise it would zoom the page.
addEventListener('wheel', event => event.ctrlKey && event.preventDefault(), { passive: false });
// Otherwise the middle button starts to scroll.
addEventListener('mousedown', event => event.button === 1 && event.preventDefault());

// Keeps the keyboard where it was when the pointer presses a button.
const leaveFocus = field => {
  let since = 0;
  addEventListener('focus', event => { if (event.target === window) since = event.timeStamp; });
  addEventListener('mousedown', event => event.target !== field && event.preventDefault());
  // Unlike the event above, it also comes from disabled buttons.
  addEventListener('pointerdown', event => {
    if (event.target === field) return;
    // The press is older than the focus that it brought. What floats takes the keys without ever getting the focus.
    if (event.timeStamp <= since || !document.hasFocus()) send('press');
  });
};

// The shell can't see where the pointer is while a button is down, and would hide what hides by itself.
const holdOpen = () => {
  const tell = on => event => event.button <= 0 && send('held', on);
  addEventListener('pointerdown', tell(1));
  addEventListener('pointerup', tell(0));
  addEventListener('pointercancel', tell(0));
};

// Lets the user drag the slots of a list into order. `dropped` gets the slot and its new place.
let lift;
const sortable = (list, isUpright, dropped) => {
  const DRAG_START = 5;
  const [start, size, pointer] = isUpright ? ['top', 'height', 'clientY'] : ['left', 'width', 'clientX'];
  const startOf = element => element.getBoundingClientRect()[start];
  const move = way => isUpright ? `0 ${way}px` : `${way}px`;
  const slots = () => [...list.querySelectorAll('.slot')];
  // Lets the element slide from where it was before the change.
  const glide = (element, change) => {
    const before = startOf(element);
    element.glide?.cancel();
    change();
    if (still.matches) return;
    const from = { translate: move(before - startOf(element)) };
    element.glide = element.animate([from, {}], { duration: 165, easing: 'cubic-bezier(.16, 1, .3, 1)' });
  };
  // Moves the other one, because this one would lose the focus.
  const step = (slot, way) => {
    const other = way > 0 ? slot.nextElementSibling : slot.previousElementSibling;
    glide(other, () => way > 0 ? slot.before(other) : slot.after(other));
  };
  const follow = () => {
    const { slot, at, grip } = lift;
    const way = () => at - grip - startOf(slot);
    const half = other => other?.matches('.slot') ? other.getBoundingClientRect()[size] / 2 : Infinity;
    while (way() > half(slot.nextElementSibling)) step(slot, 1);
    while (-way() > half(slot.previousElementSibling)) step(slot, -1);
    slot.firstChild.style.translate = move(way());
  };
  const putDown = keep => {
    if (!lift) return;
    const { slot, from, moving, late } = lift;
    lift = undefined;
    if (!moving) return;
    slot.classList.remove('lifted');
    document.body.classList.remove('dragging');
    const to = slots().indexOf(slot);
    glide(slot.firstChild, () => {
      slot.firstChild.style.translate = '';
      for (let place = to; !keep && place !== from; place += Math.sign(from - to)) step(slot, from - to);
    });
    if (keep && to !== from) dropped(slot, to);
    // The shell sends the new order after a drop.
    else late?.();
  };
  list.addEventListener('pointerdown', event => {
    const slot = event.target.closest('.slot');
    lift = undefined;
    if (event.button !== 0 || event.pointerType === 'touch' || !slot) return;
    lift = { slot, from: slots().indexOf(slot), origin: event[pointer], grip: event[pointer] - startOf(slot) };
  });
  addEventListener('pointermove', event => {
    if (!lift || !list.contains(lift.slot) || !(event.buttons & 1)) return;
    lift.at = event[pointer];
    if (!lift.moving) {
      if (Math.abs(lift.at - lift.origin) < DRAG_START) return;
      // Also keeps the drag from ending in a click.
      document.documentElement.setPointerCapture(event.pointerId);
      lift.moving = true;
      lift.slot.classList.add('lifted');
      document.body.classList.add('dragging');
    }
    follow();
  });
  addEventListener('pointerup', () => putDown(true));
  addEventListener('pointercancel', () => putDown(false));
  addEventListener('keydown', event => event.key === 'Escape' && putDown(false));
};
// A list that changes would take what the user drags from their hand.
const afterDrag = change => {
  if (!lift?.moving) return change();
  lift.late = change;
};
// Puts the elements in this order, and keeps the focus.
const arrange = (list, elements) => {
  const focused = document.activeElement;
  [...list.querySelectorAll('.slot')].filter(slot => !elements.includes(slot)).forEach(slot => slot.remove());
  elements.forEach((element, index) => {
    if (list.children[index] !== element) list.insertBefore(element, list.children[index]);
  });
  if (focused !== document.activeElement && focused.isConnected) focused.focus();
};
