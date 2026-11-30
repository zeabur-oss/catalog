---
default: minor
---

# Zeabur Builder sets the agent's API key with two text inputs

The new inputs `agentApiKeySecret` (the Secret's name, `model` by default) and `agentApiKeyKey` set the chart's `agent.auth` to an API key, so an installer that has no map input values, such as Zeabur OSS, can turn the agent on. `agentAuth` stays for service account federation and token exchange, and replaces both inputs when set.
