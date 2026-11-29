# Changelog

## 0.1.1

- `phron ssh-proxy` and `tunnel.Dial`: the WebSocket connection honours `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` (an `http://` proxy via `CONNECT`, with basic auth from the URL); before, only the sign-in request did.

## 0.1.0

- `phron ssh-proxy`: an SSH ProxyCommand that reaches a Server through the Phron API.
