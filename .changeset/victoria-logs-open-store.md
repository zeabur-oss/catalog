---
default: patch
---

# VictoriaLogs leaves its store's NetworkPolicy to Zeabur OSS

The VictoriaLogs component no longer ships a NetworkPolicy on its log store. Zeabur OSS suggests one on its cluster page that lets in the collector, vmagent, Zeabur OSS and Zeabur Proxy.
