// What the Mac flows and the Android flows (../android-ui) both need. No npm packages.
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** A WebDriver call to the Appium server at `server`. */
export function webdriver(server) {
  return async (method, path, body, ms = 180000) => {
    // A hung call must name itself: the abort alone does not say which one it was.
    const what = method + ' ' + path + (body?.script ? ' ' + body.script + ' ' + JSON.stringify(body.args).slice(0, 80) : '');
    const res = await fetch(server + path, {
      method,
      headers: { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(ms),
    }).catch((e) => {
      throw new Error(what + ': ' + e.message);
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(what + ': ' + String(json.value?.message ?? res.status).slice(0, 300));
    return json.value;
  };
}

/** Polls until `probe` returns true. The failure names the check and what was seen instead. */
export async function check(name, probe, ms = 6000) {
  const end = Date.now() + ms;
  for (;;) {
    const seen = await probe();
    if (seen === true) return;
    if (Date.now() > end) throw new Error('check ' + name + ': saw ' + JSON.stringify(seen));
    await sleep(150);
  }
}

/** The one line a flow gets: passed or not, how many runs, the median time, and each miss. */
export function summary(flow, seconds, misses) {
  const median = [...seconds].sort((a, b) => a - b)[Math.floor(seconds.length / 2)];
  return [misses.length ? 'FAIL' : 'ok  ', flow.padEnd(9), seconds.length - misses.length + '/' + seconds.length,
    Math.round(median) + ' s', ...misses].join('  ');
}
