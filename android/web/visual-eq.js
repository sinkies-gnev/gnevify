(() => {
'use strict';
const clamp = value => Math.max(-12, Math.min(12, value));
const position = gain => (12 - clamp(gain)) / 24 * 100;
function gainAt(y, rect, offset = 0) {
  if (!(rect.height > 0) || !Number.isFinite(y)) return null;
  return clamp(Math.round((12 - (y - offset - rect.top) / rect.height * 24) * 2) / 2) || 0;
}
const db = value => `${value > 0 ? '+' : ''}${String(value).replace('.', ',')} дБ`;
const frequency = hz => hz < 1000 ? `${hz} Гц` : `${hz / 1000} кГц`;

function mount(chart, bands, change, persist) {
  if (!chart) return null;
  const plot = chart.querySelector('.eq-plot');
  const lanes = chart.querySelector('.eq-point-controls');
  const axis = chart.querySelector('.eq-response-frequencies');
  const line = chart.querySelector('.eq-response-line');
  const fill = chart.querySelector('.eq-response-fill');
  const guides = chart.querySelector('.eq-response-bands');
  const readout = chart.querySelector('.eq-readout');
  let state, selected = -1, drag = null;
  const xs = bands.map((_, i) => (i + .5) * 1000 / bands.length);
  const make = (tag, className) => Object.assign(chart.ownerDocument.createElement(tag), {className});

  function show(i) {
    if (i < 0 || selected !== i || !state) return;
    readout.textContent = `${frequency(bands[i])} · ${db(state.gains[i])}`;
  }
  function select(i) {
    if (selected >= 0) handles[selected].removeAttribute('data-selected');
    selected = i;
    handles[i].setAttribute('data-selected', '');
    show(i);
  }
  const handles = bands.map((hz, i) => {
    const label = make('span', '');
    label.textContent = hz < 1000 ? hz : `${hz / 1000}k`;
    axis.append(label);
    const lane = make('div', 'eq-point-lane');
    const handle = make('div', 'eq-point');
    handle.tabIndex = 0;
    handle.setAttribute('role','slider');
    handle.setAttribute('aria-label', frequency(hz));
    handle.setAttribute('aria-orientation','vertical');
    handle.setAttribute('aria-valuemin','-12');
    handle.setAttribute('aria-valuemax','12');
    handle.append(make('span', 'eq-point-dot'));
    lane.append(handle); lanes.append(lane);

    handle.addEventListener('focus', () => select(i));
    handle.addEventListener('pointerdown', event => {
      if (!state || drag || event.button !== 0) return;
      const rect = plot.getBoundingClientRect();
      if (!rect.height) return;
      // Preserve the grab offset so a touch near the edge of the target never jumps.
      const centre = rect.top + rect.height * position(state.gains[i]) / 100;
      handle.setPointerCapture(event.pointerId);
      drag = {id:event.pointerId, offset:event.clientY - centre, changed:false};
      handle.setAttribute('data-dragging','');
      select(i);
    });
    handle.addEventListener('pointermove', event => {
      if (drag?.id !== event.pointerId) return;
      const value = gainAt(event.clientY, plot.getBoundingClientRect(), drag.offset);
      if (value === null || state.gains[i] === value) return;
      drag.changed = true;
      change(i, value, false);
    });
    function finish(event) {
      if (drag?.id !== event.pointerId) return;
      const changed = drag.changed;
      drag = null;
      handle.removeAttribute('data-dragging');
      if (changed) persist();
    }
    for (const type of ['pointerup','pointercancel','lostpointercapture']) handle.addEventListener(type, finish);
    handle.addEventListener('keydown', event => {
      if (!state) return;
      const value = state.gains[i];
      const byKey = {ArrowUp:value+.5,ArrowRight:value+.5,ArrowDown:value-.5,ArrowLeft:value-.5,
        PageUp:value+3,PageDown:value-3,Home:-12,End:12};
      if (!Object.prototype.hasOwnProperty.call(byKey,event.key)) return;
      event.preventDefault();
      select(i);
      change(i, clamp(Math.round(byKey[event.key] * 2) / 2), true);
    });
    return handle;
  });
  guides.setAttribute('d', xs.map(x => `M${x} 0V100`).join(' '));
  return settings => {
    state = settings;
    chart.dataset.enabled = String(settings.enabled);
    const ys = settings.gains.map(position);
    handles.forEach((handle,i) => {
      const value = settings.gains[i];
      handle.style.top = `${ys[i]}%`;
      handle.setAttribute('aria-valuenow',String(value));
      handle.setAttribute('aria-valuetext',db(value));
    });
    // This is the band gain curve, not the summed DSP frequency response.
    // Horizontal tangents at each handle keep the curve smooth without overshooting.
    let path = `M0 ${ys[0]}H${xs[0]}`;
    for (let i=1; i<xs.length; i++) {
      const mid = (xs[i-1]+xs[i])/2;
      path += `C${mid} ${ys[i-1]} ${mid} ${ys[i]} ${xs[i]} ${ys[i]}`;
    }
    path += 'H1000';
    line.setAttribute('d',path);
    fill.setAttribute('d',`${path}V50H0Z`);
    show(selected);
  };
}
window.GnevifyEQEditor = Object.freeze({gainAt,position,mount});
})();
