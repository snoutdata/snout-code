// Loaded into a Playwright run with NODE_OPTIONS=--require, when the Browser window watches
// tests. Each Chromium a worker launches also listens on a debugging port of its own, whose
// number is written to a file in SNOUT_WATCH_DIR, where SnoutCode finds it. A launch that does
// not work this way is made again as the project asked for it: watching never fails a test.
'use strict';
const Module = require('node:module');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');

const dir = process.env.SNOUT_WATCH_DIR;
const patched = new WeakSet();
let launches = 0;

const freePort = () =>
  new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

// The launch options the configuration gives: kept on the browser type, or on Playwright itself
// in later versions. What is passed to launch() replaces them, so their arguments go along.
const configured = (type) => type._defaultLaunchOptions || (type._playwright && type._playwright._defaultLaunchOptions) || {};

function patch(type) {
  patched.add(type);
  const launch = type.launch;
  type.launch = async function (options = {}) {
    // Only in a worker, where the tests and their browsers run. Playwright says it is one after
    // the process has started, so it is asked here and not when this file loads.
    if (process.env.TEST_WORKER_INDEX === undefined) return launch.call(this, options);
    const args = [...(options.args || configured(this).args || [])];
    if (args.some((a) => a.startsWith('--remote-debugging-'))) return launch.call(this, options);
    let browser;
    let port;
    try {
      port = await freePort();
      browser = await launch.call(this, { ...options, args: [...args, `--remote-debugging-port=${port}`] });
    } catch {
      return launch.call(this, options);
    }
    try {
      const file = path.join(dir, `${process.pid}-${++launches}`);
      fs.writeFileSync(`${file}.part`, String(port));
      fs.renameSync(`${file}.part`, file);
    } catch {
      // Not watched, then; the test goes on.
    }
    return browser;
  };
}

if (dir) {
  const load = Module._load;
  Module._load = function (request) {
    const loaded = load.apply(this, arguments);
    try {
      if (typeof request === 'string' && request.includes('playwright-core')) {
        const type = loaded && loaded.chromium;
        if (type && typeof type.launch === 'function' && !patched.has(type)) patch(type);
      }
    } catch {
      // A module that answers oddly is not Playwright's.
    }
    return loaded;
  };
}
