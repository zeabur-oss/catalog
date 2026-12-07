package main

import (
	"github.com/zeabur-oss/catalog/tools/internal/catalog"
	"github.com/zeabur-oss/catalog/tools/internal/templates"
)

// The full tier uses these inputs to install what it measures.
var fullOverrides = map[string]map[string]string{
	"metrics-server": {"metrics-server": `args:
  # kind's kubelets serve self-signed certificates.
  - --metric-resolution=15s
  - --kubelet-insecure-tls
`},
	"traefik": {"traefik": `service:
  spec:
    # kind has no load balancer; helm --wait would wait for an external IP forever.
    type: NodePort
`},
	"longhorn": {"longhorn": `defaultSettings:
  # e2e uninstalls after every test; the chart refuses to without it.
  deletingConfirmationFlag: true
`},
	"local-path-provisioner": {"local-path-provisioner": `storageClass:
  # k3s, RKE2's test cluster and KubeSolo already have a class named
  # local-path, owned by their own add-on.
  name: local-path-catalog
`},
	"velero": {"velero": `configuration:
  # Otherwise Velero copies the smoke Backup back from the store after
  # the smoke checks delete it.
  backupSyncPeriod: 0s
`},
}

// The Tailscale operator requires a real OAuth client to become ready.
var fullUnready = map[string]bool{"tailscale-operator": true}

// The setup script installs Longhorn prerequisites on each node.
var fullNodeSetup = map[string]string{
	"longhorn": "apt-get update -qq && apt-get install -y -qq open-iscsi nfs-common && systemctl enable --now iscsid",
}

// Component settings and Secrets for full-tier installs.
var fullComponentValues = map[string]catalog.ComponentE2E{
	"tailscale-operator": {
		Secrets: map[string]map[string]string{
			"operator-oauth": {"client_id": "catalog-ci", "client_secret": "catalog-ci"},
		},
	},
	"velero": {
		Values: map[string]map[string]any{
			"velero": {"configuration": map[string]any{"backupStorageLocation": []any{map[string]any{"name": "default", "annotations": map[string]any{"helm.sh/resource-policy": "keep"}, "provider": "aws", "default": true, "caCertRef": map[string]any{"name": "velero-ca", "key": "ca.crt"}, "bucket": "{{.S3.Bucket}}", "config": map[string]any{"region": "us-east-1", "s3ForcePathStyle": "true", "customerKeyEncryptionSecret": "velero-backup-key/key", "s3Url": "{{.S3.Endpoint}}"}}}}},
		},
		Secrets: map[string]map[string]string{
			"velero-credentials": {"cloud": "[default]\naws_access_key_id={{.S3.AccessKey}}\naws_secret_access_key={{.S3.SecretKey}}\n"},
			"velero-ca":          {"ca.crt": "{{.S3.CA}}"},
		},
	},
	"zeabur-builder": {
		Values: map[string]map[string]any{
			"builder": {"agent": map[string]any{"enabled": true, "provider": "openai", "model": "catalog-e2e", "baseUrl": "https://model.invalid/v1", "auth": map[string]any{"type": "tokenExchange", "tokenExchange": map[string]any{"serviceAccountName": "builder-agent", "audience": "api://catalog-e2e", "url": "https://token.invalid/token", "subjectField": "subject_token", "form": map[string]any{"grant_type": "urn:ietf:params:oauth:grant-type:token-exchange"}}}}},
		},
	},
}

// Input values shared by every template that declares them.
var fullTemplateInputs = map[string]string{
	"adminEmail":     "admin@example.test",
	"ownerEmail":     "owner@example.test",
	"providerSecret": "e2e-provider",
}

// Inputs and prerequisites for full-tier templates that need extra setup.
var fullTemplateValues = map[string]templates.E2EValues{
	"dify": {
		S3: true,
		Inputs: map[string]string{
			"storageEndpoint": "{{ .S3.Endpoint }}",
			"storageRegion":   "us-east-1",
			"storageBucket":   "{{ .S3.Bucket }}",
			"storageSecret":   "e2e-s3",
			"storageCASecret": "e2e-s3",
			"storageCAFile":   "/storage-ca/ca.crt",
		},
	},
	"ghost": {
		Inputs: map[string]string{
			"smtpHost":   "smtp.example.test",
			"smtpPort":   "587",
			"smtpSecure": "false",
			"smtpFrom":   "ghost@example.test",
			"smtpSecret": "e2e-smtp",
		},
		Setup: `apiVersion: v1
kind: Secret
metadata: {name: e2e-smtp}
stringData: {username: e2e, password: e2e}
`,
	},
	"hermes-agent": {
		Inputs: map[string]string{
			"model":       "e2e-model",
			"adminDomain": "admin.hermes-agent.example.test",
		},
		Setup: `apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
`,
	},
	"librechat": {
		Setup: `apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
`,
	},
	"lobechat": {
		Setup: `apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
`,
	},
	"openclaw": {
		Inputs: map[string]string{
			"llmBaseUrl": "https://llm.example.test/v1",
			"llmModel":   "e2e-model",
		},
		Setup: `apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
`,
	},
}
