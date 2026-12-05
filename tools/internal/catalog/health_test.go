package catalog

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestHealthCheckRunsAsOneKubectlWait(t *testing.T) {
	labels := &LabelSelector{MatchLabels: map[string]string{"b": "2", "a": "1"}}
	for _, c := range []struct {
		name  string
		check Health
		want  string
	}{
		{"condition by name", Health{Resource: HealthResource{APIVersion: "apiregistration.k8s.io/v1", Kind: "APIService", Name: "v1beta1.metrics.k8s.io"}, Condition: "Available"},
			"wait --for=condition=Available apiservice.v1.apiregistration.k8s.io/v1beta1.metrics.k8s.io --timeout=60s"},
		{"pod by selector", Health{Resource: HealthResource{APIVersion: "v1", Kind: "Pod", Selector: labels, Namespace: "web"}},
			"wait --for=condition=Ready pod -l a=1,b=2 -n web --timeout=60s"},
		{"every object", Health{Resource: HealthResource{APIVersion: "longhorn.io/v1beta2", Kind: "Node", Selector: &LabelSelector{}, Namespace: "longhorn-system"}, Condition: "Ready"},
			"wait --for=condition=Ready node.v1beta2.longhorn.io --all -n longhorn-system --timeout=60s"},
	} {
		w, err := c.check.Wait()
		if err != nil {
			t.Fatalf("%s: %v", c.name, err)
		}
		if got := strings.Join(w.Args("", "60s"), " "); got != c.want {
			t.Errorf("%s: kubectl %s, want kubectl %s", c.name, got, c.want)
		}
	}
	w, err := Health{Resource: HealthResource{APIVersion: "apps/v1", Kind: "Deployment", Name: "web", Namespace: "web"}}.Wait()
	if err != nil || w.Condition != "" {
		t.Errorf("a Deployment waits by kstatus, not a condition: %+v, %v", w, err)
	}
}

func TestLoadRefusesAComponentFileOutsideItsDirectory(t *testing.T) {
	for _, c := range []struct {
		files []string
		ok    bool
	}{
		{[]string{"traefik/component.yaml", "traefik/README.md", "traefik/README.zh-TW.md"}, true},
		{[]string{"traefik.yaml"}, false},
		{[]string{"traefik/component.yaml", "traefik.README.md"}, false},
		{[]string{"ingress/traefik.yaml"}, false},
		{[]string{"traefik/component.yaml", "traefik/values.yaml"}, false},
		{[]string{"traefik/component.yaml", "traefik/charts/values.yaml"}, false},
	} {
		root := t.TempDir()
		for _, f := range c.files {
			path := filepath.Join(root, "components", f)
			if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(path, []byte("kind: Component\n"), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		if _, err := Load(root); (err == nil) != c.ok {
			t.Errorf("Load of %v: error %v, want ok %v", c.files, err, c.ok)
		}
	}
}
