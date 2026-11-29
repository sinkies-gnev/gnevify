(() => {
'use strict';
const offset = -0.691;
const energyAt = lufs => 10 ** ((lufs - offset) / 10);
const lufsAt = energy => offset + 10 * Math.log10(energy);
const peakCeiling = 10 ** (-1 / 20);

// ITU-R BS.1770 K-weighting, computed at the context sample rate.
function weighting(rate) {
 const k = Math.tan(Math.PI * 1681.974450955533 / rate);
 const q = 0.7071752369554196;
 const high = 10 ** (3.999843853973347 / 20);
 const mid = high ** 0.4996667741545416;
 const a = 1 + k / q + k * k;
 const shelf = [(high + mid*k/q + k*k)/a, 2*(k*k-high)/a, (high-mid*k/q+k*k)/a,
                2*(k*k-1)/a, (1-k/q+k*k)/a];
 const r = Math.tan(Math.PI * 38.13547087602444 / rate);
 const s = r / 0.5003270373238773;
 const b = 1 + s + r*r;
 return [shelf, [1, -2, 1, 2*(r*r-1)/b, (1-s+r*r)/b]];
}
function filter([b0,b1,b2,a1,a2]) {
 let z1 = 0, z2 = 0;
 return x => {
  const y = b0*x + z1;
  z1 = b1*x - a1*y + z2;
  z2 = b2*x - a2*y;
  return y;
 };
}
function createMeter(rate) {
 const coefficients = weighting(rate);
 const channels = Array.from({length:2}, () => coefficients.map(filter));
 const bins = new Float64Array(1201);
 const subblock = Math.round(rate / 10);
 const recent = new Float64Array(4);
 let peak=0, sum=0, frames=0, blocks=0;
 function add(input) {
  const length = input[0]?.length || 0;
  const count = Math.min(input.length, channels.length);
  for (let frame=0; frame<length; frame++) {
   for (let ch=0; ch<count; ch++) {
    const x = input[ch][frame] || 0;
    peak = Math.max(peak, Math.abs(x));
    const [shelf, highpass] = channels[ch];
    const y=highpass(shelf(x));
    sum += y*y;
   }
   if (++frames !== subblock) continue;
   recent[blocks++ % 4] = sum / subblock;
   sum=0; frames=0;
   if (blocks < 4) continue;
   const mean = (recent[0]+recent[1]+recent[2]+recent[3])/4;
   if (mean >= energyAt(-70)) {
    const index = Math.max(0, Math.min(bins.length-1, Math.round((lufsAt(mean)+70)*10)));
    bins[index]++;
   }
  }
 }
 function meanAbove(floor) {
  let total=0, count=0;
  for (let idx=Math.max(0,Math.ceil((floor+70)*10)); idx<bins.length; idx++) {
   if (!bins[idx]) continue;
   total += energyAt(idx/10-70)*bins[idx];
   count += bins[idx];
  }
  return count ? total/count : 0;
 }
 function measure() {
  if (blocks < 30) return null;
  const mean=meanAbove(-70);
  if (!mean) return null;
  const gated=meanAbove(Math.max(-70,lufsAt(mean)-10));
  return gated ? {lufs:lufsAt(gated),peak,seconds:blocks/10} : null;
 }
 return {add,measure};
}
function gain(measurement) {
 if (!measurement || !Number.isFinite(measurement.lufs) || !Number.isFinite(measurement.peak) || measurement.peak<=0) return 1;
 return Math.min(10 ** (Math.min(12,-14-measurement.lufs)/20), peakCeiling / measurement.peak);
}
window.GnevifyLoudness = Object.freeze({createMeter,gain});
})();
