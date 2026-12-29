import type { IncomingHttpHeaders } from 'node:http';
import type { ProxyOptions } from 'vite';

/**
 * The `Origin` to send to the server for a request to the development server:
 * the server's own for the development server's own page, and otherwise
 * whatever came, which the server then refuses.
 */
export function originFor(headers: IncomingHttpHeaders, target: string): string | undefined {
  const { origin, host } = headers;
  const local = /^(localhost|127\.0\.0\.1|\[::1\]):\d+$/;
  const own = host !== undefined && local.test(host) && origin === `http://${host}`;
  return own ? target : origin;
}

/** Passes requests on to a server, as its own; see `docs/SERVER.md`. */
export function passOn(target: string): ProxyOptions {
  return {
    target,
    changeOrigin: true,
    configure(proxy) {
      proxy.on('proxyReq', (sent, received) => {
        const origin = originFor(received.headers, target);
        if (origin !== undefined) sent.setHeader('origin', origin);
      });
    },
  };
}
