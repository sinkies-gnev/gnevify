(() => {
  'use strict';

  const eq = window.GnevifyEQ;
  const chart = document.getElementById('eq-response');
  if (!eq || !chart) return;

  const enabled = document.getElementById('eq-enabled');
  const preamp = document.getElementById('eq-preamp');
  const bands = document.getElementById('eq-bands');
  const presets = document.getElementById('eq-presets');
  const scale = chart.querySelector('.eq-response-scale');
  const axis = chart.querySelector('.eq-response-frequencies');
  const line = chart.querySelector('.eq-response-line');
  const fill = chart.querySelector('.eq-response-fill');
  const grid = chart.querySelector('.eq-response-bands');
  const caption = chart.querySelector('.eq-response-label').firstChild;
  const OfflineContext = window.OfflineAudioContext || window.webkitOfflineAudioContext;
  const referenceSampleRate = 48000;
  const pointCount = 241;
  const first = eq.bands[0];
  const last = eq.bands[eq.bands.length - 1];
  const span = Math.log(last / first);
  const xFor = hz => Math.log(hz / first) / span * 1000;
  const frequencies = Float32Array.from({ length: pointCount }, (_, i) => first * Math.exp(span * i / (pointCount - 1)));
  const magnitude = new Float32Array(pointCount);
  const phase = new Float32Array(pointCount);
  const response = new Float64Array(pointCount);
  let filters;
  let frame;

  for (const hz of eq.bands) {
    const label = document.createElement('span');
    label.textContent = hz < 1000 ? hz : `${hz / 1000}k`;
    label.style.left = `${xFor(hz) / 10}%`;
    axis.append(label);
  }
  grid.setAttribute('d', eq.bands.map(hz => `M${xFor(hz).toFixed(2)} 0V100`).join(' '));

  function referenceFilters() {
    if (!filters) {
      // Reuse the playback chain in an offline context that is never rendered.
      const context = new OfflineContext(1, 1, referenceSampleRate);
      filters = eq.createChain(context, context.createGain()).filters;
    }
    return filters;
  }

  function draw() {
    frame = undefined;
    const settings = eq.clean({
      enabled: enabled.checked,
      preamp: preamp.valueAsNumber,
      gains: Array.from(bands.querySelectorAll('input'), input => input.valueAsNumber),
    });
    let active = false;
    response.fill(0);
    if (settings.enabled && OfflineContext) {
      try {
        response.fill(settings.preamp);
        referenceFilters().forEach((filter, index) => {
          const gain = settings.gains[index];
          if (!gain) return;
          filter.gain.value = gain;
          filter.getFrequencyResponse(frequencies, magnitude, phase);
          for (let i = 0; i < pointCount; i++) response[i] += 20 * Math.log10(magnitude[i]);
        });
        active = true;
      } catch {
        response.fill(0);
      }
    }
    chart.dataset.enabled = String(active);
    const label = settings.enabled && !active ? 'АЧХ недоступна ' : 'АЧХ ';
    if (caption.nodeValue !== label) caption.nodeValue = label;

    // Expand the axis when stacked filters and preamp exceed the base range.
    const peak = response.reduce((max, db) => Math.max(max, Math.abs(db)), 0);
    const range = Math.max(12, Math.ceil((peak - 0.0001) / 12) * 12);
    const labels = [`+${range}`, `+${range / 2}`, '0', `−${range / 2}`, `−${range}`];
    Array.from(scale.children).forEach((element, index) => {
      if (element.textContent !== labels[index]) element.textContent = labels[index];
    });
    let path = '';
    for (let i = 0; i < pointCount; i++) {
      const x = (i / (pointCount - 1) * 1000).toFixed(2);
      const y = (50 - response[i] / range * 50).toFixed(2);
      path += `${i ? 'L' : 'M'}${x} ${y}`;
    }
    line.setAttribute('d', path);
    fill.setAttribute('d', `${path}V100H0Z`);
  }

  function schedule() {
    if (frame === undefined) frame = requestAnimationFrame(draw);
  }

  enabled.addEventListener('change', schedule);
  preamp.addEventListener('input', schedule);
  bands.addEventListener('input', schedule);
  presets.addEventListener('click', schedule);
  schedule();
})();
