## Introduction

[GOST](https://gost.run/en/) is a proxy server. Apps and tools send their traffic to it, and websites then see the address of your server.

This template runs one GOST with two proxies that share a password: an HTTP proxy on port `8080`, which also carries HTTPS, and a SOCKS5 proxy on port `1080`. Only the cluster can reach them until you open a port.

## Getting started

1. In Zeabur OSS, open the `gost` service. When **Overview** shows its replica as ready, the proxy is up.
2. Get the password. Open **Variables** and click the eye icon next to `PROXY_PASSWORD`. Without Zeabur OSS, read Secret `gost-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret gost-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

   The user name is always `proxy`.

3. Send the traffic of an app in the same project through the proxy. Many apps read these variables. Add them to the app under **Variables**, with your password in place of `<password>`:

   ```sh
   HTTP_PROXY=http://proxy:<password>@gost:8080
   HTTPS_PROXY=http://proxy:<password>@gost:8080
   NO_PROXY=localhost,127.0.0.1,.svc,.cluster.local
   ```

   `HTTPS_PROXY` also starts with `http://`. HTTPS websites stay encrypted from the app to the website. Add the names of other services that the app uses, such as `postgresql-rw`, to `NO_PROXY`. Some tools, such as curl, read `http_proxy` in lowercase only.

4. For an app that asks for a SOCKS5 proxy, enter host `gost`, port `1080`, user `proxy` and the password, or use one address:

   ```text
   socks5h://proxy:<password>@gost:1080
   ```

   With `socks5h`, the proxy looks up the names of websites. With `socks5`, the app does.

## Configuration

### Use the proxy from your own computer

Open **Networking** of the `gost` service. Under **Addresses**, click **Open a port** and choose `8080` for HTTP or `1080` for SOCKS5. Review and apply the change. When the new address appears, test the one you opened:

```sh
curl -x http://proxy:<password>@<address>:8080 https://ifconfig.me
curl -x socks5h://proxy:<password>@<address>:1080 https://ifconfig.me
```

The answer is the address that websites see. Clients send the password without encryption, so limit in your firewall who can connect, and close the port when you no longer need it. See [Expose a port to the internet](https://oss.zeabur.com/docs/zeabur/configure/networking/#expose-a-port-to-the-internet) in the Zeabur OSS docs.

### Change the password

Open **Variables** of the `gost` service, click **Edit**, then **Edit in the secret** below `PROXY_PASSWORD`. Enter a new value for `password`, then click **Add to changes** and **Save**. In the window that opens, click **Restart it too** and apply the changes. The password is part of an address, so use only letters, digits, `-` and `_`. Update the apps that use the proxy.

### Block an address range

The proxy can reach the other services of the project. To block a range, open **Settings** of the `gost` service, switch to **YAML**, and add `?bypass=` with the ranges to both `-L` arguments, for example `-L=http://proxy:$(PROXY_PASSWORD)@:8080?bypass=10.0.0.0/8,192.168.0.0/16`. Then review and apply. This checks the address a client asks for. A name that points to a private address still passes. See [Bypass](https://gost.run/en/concepts/bypass/).

## Troubleshooting

### The proxy answers 407, or the client reports an authentication error

The user name or password is wrong or missing. The user name is `proxy`. Copy the password again without spaces.

### An app ignores the proxy

Not every app reads `HTTP_PROXY` and `HTTPS_PROXY`. Look for a proxy setting in the app itself. The **Logs** tab of `gost` shows a line for each connection, so you can see whether the app uses the proxy.

### An app no longer reaches another service of the project

The app may send that traffic to the proxy too. Add the name of the service to `NO_PROXY` of the app and restart it.
