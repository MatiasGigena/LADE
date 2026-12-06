Issue: when the worker's egress gateway reaches the internet through an upstream HTTP proxy (`HTTPS_PROXY`), every
proxy problem is refused with the single decision code `proxy_failed`, so the gateway log cannot tell a typo in the
proxy host from a dead proxy or a proxy that rejects our credentials.

Make the refusal name its cause:

- `proxy_resolution_failed` when the proxy host name does not resolve;
- `proxy_unreachable` when no proxy address accepts a connection;
- `proxy_handshake_failed` when the CONNECT exchange fails (I/O error or timeout);
- `proxy_refused` when the proxy answers with a non-2xx status, or sends tunnel bytes before the client did.

All of them stay `502`. For `proxy_refused`, log the proxy's HTTP status; never log credentials.

Implement this fully in this repository and leave the result in the working tree.
