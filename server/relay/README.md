# Relay of the squads

An [ntfy](https://ntfy.sh) server that only takes the topics of Rublens. The messages are encrypted by the
players: the relay cannot read them. It keeps them for 12 hours, for the mates who join late.

## Installation (Debian 13), as root

```sh
apt install -y ntfy
install -m 644 server.yml /etc/ntfy/server.yml      # set base-url to your own address
install -d -o _ntfy -g _ntfy -m 750 /var/cache/ntfy /var/lib/ntfy
systemctl enable ntfy && systemctl restart ntfy      # the package may have started it already
runuser -u _ntfy -- ntfy access everyone 'rublens-*' read-write
curl http://127.0.0.1:2586/v1/health
```

Then let only the reverse proxy reach port 2586. The limits count the last address of the `X-Forwarded-For`
it sends. If the proxy only sees a gateway, all players share one limit: `curl https://…/v1/account` from two
networks must show two separate counters.

## Nginx Proxy Manager

Proxy host: the subdomain, to `http`, the address of the machine, port `2586`. SSL: a certificate, "Force
SSL". Advanced:

```nginx
location / {
    access_log off;
    proxy_buffering off;
    proxy_read_timeout 3m;
    include /etc/nginx/conf.d/include/proxy.conf;
}
```

Without `proxy_buffering off`, the positions can arrive late. `access_log off` keeps the addresses of the
players out of its log.
