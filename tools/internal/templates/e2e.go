package templates

import (
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"text/template"
	"time"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
)

const selfSignedIssuer = "ci-selfsigned"

// E2EValues holds a template's full-tier inputs and prerequisites.
type E2EValues struct {
	S3     bool
	Inputs map[string]string
	Setup  string
}

// E2E installs a template, measures its idle use and removes it.
func E2E(t *catalog.Tester, r *Template, values E2EValues) (usage []catalog.PodUsage, err error) {
	ns := Namespace(r)
	useS3 := values.S3
	opts := RenderOptions{Namespace: ns, Domain: r.ID + ".example.test", ClusterIssuer: selfSignedIssuer}
	// Check safety before the cluster work, with a placeholder for the gateway address.
	s3 := &S3{Endpoint: "https://s3.example.test", Bucket: "e2e"}
	render := func() ([]byte, error) {
		inputs, err := expand(r.ID, values.Inputs, s3)
		if err != nil {
			return nil, err
		}
		opts.Inputs = inputs
		return Render(r, opts)
	}
	manifest, err := render()
	if err != nil {
		return nil, err
	}
	refs := slices.Clone(r.Requires)
	if useS3 {
		refs = append(refs, catalog.Ref{Component: S3Component})
	}
	uninstall, err := t.Install(refs)
	defer func() { err = errors.Join(err, uninstall()) }()
	if err != nil {
		return nil, err
	}
	if r.RequiresCertificates(t.Catalog) {
		issuer := []byte(`{"apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer", "metadata": {"name": "` + selfSignedIssuer + `"}, "spec": {"selfSigned": {}}}`)
		if _, err := catalog.Kubectl(issuer, "apply", "-f", "-"); err != nil {
			return nil, err
		}
		defer func() {
			_, e := catalog.Kubectl(nil, "delete", "clusterissuer", selfSignedIssuer, "--wait", "--timeout=2m")
			err = errors.Join(err, e)
		}()
		if _, err := catalog.Kubectl(nil, "wait", "clusterissuer/"+selfSignedIssuer, "--for=condition=Ready", "--timeout=3m"); err != nil {
			return nil, err
		}
	}
	if useS3 {
		var stop func() error
		if s3, stop, err = startS3(); err != nil {
			return nil, err
		}
		defer func() { err = errors.Join(err, stop()) }()
		if manifest, err = render(); err != nil {
			return nil, err
		}
	}

	// Pod Security admission applies before anything runs in the namespace.
	if err := CreateNamespace(r, ns); err != nil {
		return nil, err
	}
	defer func() { err = errors.Join(err, catalog.DeleteNamespace(ns, manifest)) }()
	if useS3 {
		if _, err := catalog.Kubectl(s3.secret(ns), "apply", "-f", "-"); err != nil {
			return nil, err
		}
	}
	if setup := strings.TrimSpace(values.Setup); setup != "" {
		if _, err := catalog.Kubectl([]byte(setup), "apply", "-n", ns, "-f", "-"); err != nil {
			return nil, fmt.Errorf("setup: %w", err)
		}
	}
	secrets, err := GenerateInputs(r, ns)
	if err != nil {
		return nil, err
	}
	// kubectl refuses to apply an empty List.
	if slices.ContainsFunc(r.Inputs, func(in Input) bool { return in.Generate != nil }) {
		if _, err := catalog.Kubectl(secrets, "apply", "-n", ns, "-f", "-"); err != nil {
			return nil, err
		}
	}
	if _, err := catalog.Kubectl(manifest, "apply", "-n", ns, "-f", "-"); err != nil {
		return nil, err
	}
	if err := catalog.WaitManifest(manifest, ns); err != nil {
		return nil, err
	}
	slog.Info("installed; waiting for idle usage to settle", "template", r.ID)
	// The NetworkPolicies select pods by TemplateLabel. A pod without it, such as
	// an operator pod, has no default deny in a shared namespace.
	if out, err := catalog.Kubectl(nil, "get", "pods", "-n", ns, "-l", TemplateLabel+"!="+r.ID, "-o", "name"); err != nil {
		return nil, err
	} else if out != "" {
		return nil, fmt.Errorf("pods without %s=%s: %s", TemplateLabel, r.ID, strings.Join(strings.Fields(out), " "))
	}
	start := time.Now()
	// The namespace is new, so every pod in it belongs to the template.
	pods, err := catalog.IdleUsage(func(podNS, _ string) bool { return podNS == ns })
	if err != nil {
		return nil, err
	}
	t.Timings.Since("settle", start)
	slog.Info("measured", "template", r.ID, "workloads", len(pods))
	return pods, nil
}

// Namespace is the namespace E2E installs r in.
func Namespace(r *Template) string { return "templates-e2e-" + r.ID }

// CreateNamespace creates ns with the Pod Security level that r needs. It
// warns at the same level, so a workload whose pods would be rejected gives a
// warning when it is applied.
func CreateNamespace(r *Template, ns string) error {
	profile := "restricted"
	for _, s := range r.Services {
		if s.PodSecurity == "baseline" {
			profile = "baseline"
		}
	}
	if _, err := catalog.Kubectl(nil, "create", "namespace", ns); err != nil {
		return err
	}
	_, err := catalog.Kubectl(nil, "label", "namespace", ns, "pod-security.kubernetes.io/enforce="+profile,
		"pod-security.kubernetes.io/audit=restricted", "pod-security.kubernetes.io/warn="+profile)
	return err
}

// E2EOptions returns the render options of the e2e run of r: Namespace(r), a
// placeholder domain and issuer, and values with their text/template expanded
// against a placeholder S3 gateway.
func E2EOptions(r *Template, values E2EValues) (RenderOptions, error) {
	inputs, err := expand(r.ID, values.Inputs, &S3{Endpoint: "https://s3.example.test", Bucket: "e2e"})
	if err != nil {
		return RenderOptions{}, err
	}
	return RenderOptions{Namespace: Namespace(r), Domain: r.ID + ".example.test", ClusterIssuer: selfSignedIssuer, Inputs: inputs}, nil
}

// E2EManifest renders r with E2EOptions.
func E2EManifest(r *Template, values E2EValues) ([]byte, error) {
	opts, err := E2EOptions(r, values)
	if err != nil {
		return nil, err
	}
	return Render(r, opts)
}

// expand executes each input value as a text/template.
func expand(id string, inputs map[string]string, s3 *S3) (map[string]string, error) {
	out := map[string]string{}
	for k, v := range inputs {
		t, err := template.New(k).Option("missingkey=error").Parse(v)
		if err != nil {
			return nil, fmt.Errorf("input %s: %w", k, err)
		}
		var b strings.Builder
		if err := t.Execute(&b, map[string]any{"ID": id, "S3": s3}); err != nil {
			return nil, fmt.Errorf("input %s: %w", k, err)
		}
		out[k] = b.String()
	}
	return out, nil
}
