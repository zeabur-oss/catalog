## 简介

CrowdSec 读取 Traefik 的访问日志，找出暴力破解和扫描行为，在请求到达服务之前封禁对方的地址。封禁由 Traefik 插件在 `web` 和 `websecure` 入口完成，所以 Ingress 后面的每个应用都受保护，不用各自配置。

集群通过 Traefik 对外提供服务时，就安装它。需要 Traefik 和提供 `certificates` 的组件。安装时也会改动 Traefik：加上插件（Traefik 启动时从 plugins.traefik.io 下载），并在访问日志中保留每个客户端的地址和 User-Agent。

这个组件失效时会放行。CrowdSec API 连不上时，Traefik 继续处理流量。在线 API 是关闭的，所以没有数据离开集群。需要的密钥会自动生成。

CrowdSec 不会封禁私有地址，也不会封禁 Tailscale 和源 NAT 使用的共享地址空间 `100.64.0.0/10`。Traefik 看到的如果是节点地址而不是访客地址，封禁它会让这个节点后面的所有网站都停摆。

每个节点上的代理以特权模式运行，并只读挂载主机的 `/var/log`。代理的客户端证书能发送和读取告警，也能删除封禁决定。

## 使用方法

CrowdSec 没有 Zeabur 开源版界面。列出封禁了什么、看到了什么：

```sh
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions list
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli alerts list
```

要添加或删除封禁决定，详见 [cscli decisions 参考](https://doc.crowdsec.net/docs/cscli/cscli_decisions)。

### 先观察再封禁

在组件的设置中关闭“封禁攻击者”，就只记录攻击者。请求会照常通过，CrowdSec 仍会添加封禁决定。确认列表中没有正常访客后再开启。开启后，还在列表中的地址会马上被封禁。

### 前面有 CDN 或负载均衡器时

先在 Traefik 的设置中填“Traefik 前面的代理”，填入 CDN 或负载均衡器公布的地址。没有填的话，Traefik 记下的是代理的地址，CrowdSec 会封禁代理，后面的访客也全部无法访问。K3s 和 RKE2 自带的 Traefik，请看[修改内置组件的设置](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#修改内置组件的设置)。Traefik 前面只能有一层代理。有两层时，CrowdSec 会把第二层代理当成访客。

### 永不封禁某个地址

在组件的设置中把公司或家里的 IP 加进“永不封禁的地址”。

## 移除

移除会删除代理、本地 API 和 bouncer middleware。存放封禁决定的卷会留在 `crowdsec` Namespace。移除后，用 `kubectl -n traefik get pods` 确认 Traefik 的 Pod 正常。详见[移除组件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#移除组件)。

## 故障排除

### 正常的访客被封禁

在封禁决定中找到地址，再删除：

```sh
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions list
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions delete --ip <地址>
```

### 一直没有封禁任何地址

确认代理在运行，并且读到了 Traefik 的日志：

```sh
kubectl -n crowdsec get pods
kubectl -n crowdsec exec ds/crowdsec-agent -- cscli metrics
```
