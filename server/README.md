# Reports service

Receives the reports sent from Rublens ("Report an item") and shows them on a page behind a password.
One Python file, nothing to install besides Python 3.11 or later. It listens in plain HTTP on the local
network; a reverse proxy in front of it does the HTTPS.

## What it keeps

One folder per report: `report.json` (version, languages, sizes, what was read, the comment) and
`picture.png` (around the cursor). The address of the sender is only used in memory, to limit how much each
one sends. The service never writes it. The proxy does in its access log, unless it is turned off (below).

Limits: 12 reports an hour per sender, 400 a day in all, 4 MB each, 2 GB kept. When it is full, the oldest
reports marked as done are deleted.

## Installation (Debian 12 or later)

From a copy of this folder, as root:

```sh
apt install -y python3
install -D -m 644 rublens_reports.py /opt/rublens-reports/rublens_reports.py
install -m 644 rublens-reports.service /etc/systemd/system/
install -m 600 /dev/null /etc/rublens-reports.env
cat > /etc/rublens-reports.env <<EOF
REPORTS_PASSWORD=$(python3 -c 'import secrets; print(secrets.token_urlsafe(18))')
REPORTS_PROXY=ADDRESS_OF_THE_PROXY
EOF
systemctl daemon-reload
systemctl enable --now rublens-reports
curl http://127.0.0.1:8095/healthz
```

Replace `ADDRESS_OF_THE_PROXY` with the address the proxy connects from: only its `X-Real-IP` is
believed. The password is in `/etc/rublens-reports.env`; the user name asked by the page can be anything.
Then let only the proxy reach port 8095, in the firewall of the machine or of Proxmox.

In an unprivileged LXC container, systemd may need the "nesting" option to start the service.

## Nginx Proxy Manager

- Proxy host: the subdomain, to `http`, the address of the machine, port `8095`.
- SSL: a certificate, "Force SSL".
- Advanced: `client_max_body_size 5m;` and `access_log off;`. The second one keeps the addresses of the
  players out of its log; its error log may still hold some. Nginx Proxy Manager already sends `X-Real-IP`.

Then set the address (`https://…`) in Rublens: settings, Shortcuts, "Address of the reports".
`DEFAULT_REPORT_URL` in `crates/ts-config/src/settings.rs` is the one of the published version.

## Tests

`python3 server/test_reports.py`
