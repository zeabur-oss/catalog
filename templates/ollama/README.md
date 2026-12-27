## Introduction

[Ollama](https://github.com/ollama/ollama) runs large language models and serves them through an HTTP API.

This template runs Ollama on the CPU with a 50 GiB volume and no models preloaded. It has no public domain or sign-in. Anyone who can reach the API can manage models. Check which project policies allow other services to connect.

## Getting started

1. In Zeabur OSS, open the `ollama` service. When **Overview** shows its replica as ready, the service is up. It has no domain.
2. Connect to `http://ollama:11434` from the same project. The template’s NetworkPolicy allows client Pods in this namespace with the label below. Another policy, such as one allowing all traffic within the project, can also grant access.

   ```yaml
   templates.zeabur.com/ollama-client: "true"
   ```

3. To use the API from your own computer, forward the port, then use `http://localhost:11434`. Zeabur OSS has no UI for port forwarding, so use kubectl:

   ```sh
   kubectl -n <namespace> port-forward service/ollama 11434
   ```

4. Pull a model. Read the model's license and check its size first. The Pod has an 8 GiB memory limit, so large models do not fit. Click **Terminal** at the top of the `ollama` service page and run:

   ```sh
   ollama pull <model>
   ```

There is no password, so the template creates no Secret.

## Configuration

### Connect an OpenAI client

Ollama has an OpenAI-compatible API. Set the client's base URL to `http://ollama:11434/v1`. The client needs an API key value, but Ollama ignores it, so use any text. See [OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility) in the Ollama docs.

### List and remove models

Click **Terminal** at the top of the `ollama` service page and run:

```sh
ollama ls
ollama rm <model>
```

See [CLI reference](https://docs.ollama.com/cli) in the Ollama docs.

### Back up and restore

- Volume `ollama-data` at `/data` — Downloaded and custom models. Skip only versions you can download again.

Compare `ollama ls` with the model list saved before the backup.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### A connection from a Pod times out

Check that the client uses `http://ollama:11434` from the same namespace and has the label in Getting started.

### A model is slow or does not load

This template runs on the CPU, with an 8 GiB memory limit and one loaded model at a time. Click **Terminal** at the top of the `ollama` service page and run `ollama ps` to see what is loaded. Choose a smaller model if the model does not fit. The **Logs** tab of the service shows the reason.

```sh
ollama ps
```

See [FAQ](https://docs.ollama.com/faq) and [Troubleshooting](https://docs.ollama.com/troubleshooting) in the Ollama docs.
