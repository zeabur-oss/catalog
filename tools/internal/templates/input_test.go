package templates_test

import (
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.yaml.in/yaml/v4"

	templates "github.com/zeabur-oss/catalog/tools/internal/templates"
)

func TestRenderRequiresValidDomainAndIssuer(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "manifests.yaml"), []byte("apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app}\ndata: {host: '{{ .Domain }}'}\n"), 0600); err != nil {
		t.Fatal(err)
	}
	r := &templates.Template{}
	if err := yaml.Unmarshal([]byte(`{"services":[{"name":"app","domains":["{{ .Domain }}"]}]}`), r); err != nil {
		t.Fatal(err)
	}
	r.Dir = dir
	if _, err := templates.Render(r, templates.RenderOptions{Namespace: "test", ClusterIssuer: "issuer"}); !errors.Is(err, templates.ErrNoDomain) {
		t.Errorf("no domain: got %v", err)
	}
	for _, domain := range []string{"example.test:443", "example.test#fragment", "example.test\t", "127.0.0.1", "UPPER.test", "-bad.test", strings.Repeat("a", 64) + ".example.test"} {
		if _, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Domain: domain, ClusterIssuer: "issuer"}); !errors.Is(err, templates.ErrDomain) {
			t.Errorf("invalid domain %q: got %v", domain, err)
		}
	}
	if _, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Domain: "app.example.test"}); !errors.Is(err, templates.ErrNoClusterIssuer) {
		t.Errorf("no issuer: got %v", err)
	}
	for _, issuer := range []string{"issuer:bad", "issuer#bad", "issuer\t"} {
		if _, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Domain: "app.example.test", ClusterIssuer: issuer}); !errors.Is(err, templates.ErrClusterIssuer) {
			t.Errorf("invalid issuer %q: got %v", issuer, err)
		}
	}
	if _, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Domain: "app.example.test", ClusterIssuer: "test-issuer"}); err != nil {
		t.Fatal(err)
	}
}
func TestRenderingNeverGeneratesSecretValues(t *testing.T) {
	dir := t.TempDir()
	manifest := "apiVersion: v1\nkind: Pod\nmetadata: {name: app}\nspec:\n  containers:\n  - name: app\n    env:\n    - name: PASSWORD\n      valueFrom: {secretKeyRef: {name: app-secrets, key: password}}\n"
	if err := os.WriteFile(filepath.Join(dir, "manifests.yaml"), []byte(manifest), 0600); err != nil {
		t.Fatal(err)
	}
	r := &templates.Template{}
	if err := yaml.Unmarshal([]byte(`{"services":[{"name":"app"}],"inputs":[{"name":"password","description":"password","generate":{"type":"random","bytes":32,"encoding":"base64url"},"secretRef":{"name":"app-secrets","key":"password"},"validation":{"pattern":"^[A-Za-z0-9_-]{43}$"}}]}`), r); err != nil {
		t.Fatal(err)
	}
	r.Dir = dir
	opts := templates.RenderOptions{Namespace: "test"}
	a, err := templates.Render(r, opts)
	if err != nil {
		t.Fatal(err)
	}
	b, err := templates.Render(r, opts)
	if err != nil {
		t.Fatal(err)
	}
	if string(a) != string(b) || strings.Contains(string(a), "stringData") {
		t.Fatal("render generated secret material")
	}
	opts.Inputs = map[string]string{"password": "do-not-render"}
	if _, err = templates.Render(r, opts); !errors.Is(err, templates.ErrGenerated) {
		t.Fatalf("generated input override: got %v", err)
	}
}

func inputRecord(t *testing.T, inputs string) *templates.Template {
	t.Helper()
	r := &templates.Template{}
	if err := yaml.Unmarshal([]byte(`{"inputs":`+inputs+`}`), r); err != nil {
		t.Fatal(err)
	}
	return r
}

func generatedSecrets(t *testing.T, r *templates.Template) map[string]map[string]string {
	t.Helper()
	b, err := templates.GenerateInputs(r, "test")
	if err != nil {
		t.Fatal(err)
	}
	var list struct {
		Items []struct {
			Metadata struct {
				Name      string `json:"name"`
				Namespace string `json:"namespace"`
			} `json:"metadata"`
			StringData map[string]string `json:"stringData"`
		} `json:"items"`
	}
	if err = json.Unmarshal(b, &list); err != nil {
		t.Fatal(err)
	}
	out := make(map[string]map[string]string, len(list.Items))
	last := ""
	for _, item := range list.Items {
		if item.Metadata.Namespace != "test" || item.Metadata.Name <= last {
			t.Fatal("generated Secrets have wrong namespace or nondeterministic name ordering")
		}
		last = item.Metadata.Name
		out[item.Metadata.Name] = item.StringData
	}
	return out
}

func TestRandomInputsMeetComponentByteAndASCIIConstraints(t *testing.T) {
	r := inputRecord(t, `[
		{"name":"realtime","generate":{"type":"random","bytes":12,"encoding":"base64url"},"secretRef":{"name":"z-components","key":"realtime"},"validation":{"pattern":"[A-Za-z0-9_-]{16}"}},
		{"name":"encryption","generate":{"type":"random","bytes":16,"encoding":"hex"},"secretRef":{"name":"a-components","key":"encryption"},"validation":{"pattern":"[0-9a-f]{32}"}},
		{"name":"vault","generate":{"type":"random","bytes":32,"encoding":"hex"},"secretRef":{"name":"a-components","key":"vault"},"validation":{"pattern":"[0-9a-f]{64}"}},
		{"name":"default","generate":{"type":"random","bytes":32,"encoding":"base64url"},"secretRef":{"name":"z-components","key":"default"},"validation":{"pattern":"[A-Za-z0-9_-]{43}"}},
		{"name":"maximum","generate":{"type":"random","bytes":64,"encoding":"base64url"},"secretRef":{"name":"z-components","key":"maximum"},"validation":{"pattern":"[A-Za-z0-9_-]{86}"}}
	]`)
	secrets := generatedSecrets(t, r)
	for _, tc := range []struct {
		secret, key  string
		ascii, bytes int
		hex          bool
	}{
		{"z-components", "realtime", 16, 12, false},
		{"a-components", "encryption", 32, 16, true},
		{"a-components", "vault", 64, 32, true},
		{"z-components", "default", 43, 32, false},
		{"z-components", "maximum", 86, 64, false},
	} {
		value := secrets[tc.secret][tc.key]
		if len(value) != tc.ascii {
			t.Fatalf("%s has incorrect ASCII length", tc.key)
		}
		var decoded []byte
		var err error
		if tc.hex {
			decoded, err = hex.DecodeString(value)
		} else {
			decoded, err = base64.RawURLEncoding.DecodeString(value)
		}
		if err != nil || len(decoded) != tc.bytes {
			t.Fatalf("%s has incorrect encoding or random byte count", tc.key)
		}
	}
}

func TestGeneratedValuesRequireFullPatternMatch(t *testing.T) {
	r := inputRecord(t, `[{"name":"seed","generate":{"type":"random","bytes":32,"encoding":"base64url"},"secretRef":{"name":"app","key":"secret"},"validation":{"pattern":"[A-Za-z0-9_-]{42}"}}]`)
	if b, err := templates.GenerateInputs(r, "test"); !errors.Is(err, templates.ErrInputPattern) || len(b) != 0 {
		t.Fatalf("partial random value match: got %v", err)
	}
	r.Inputs[0].Validation.Pattern = "[A-Za-z0-9_-]{42}|[A-Za-z0-9_-]{43}"
	generatedSecrets(t, r)
}

func TestGenerateInputsRejectsInvalidNamespaces(t *testing.T) {
	r := inputRecord(t, `[{"name":"seed","generate":{"type":"random","bytes":32,"encoding":"base64url"},"secretRef":{"name":"app","key":"secret"},"validation":{"pattern":".+"}}]`)
	for _, namespace := range []string{"", "UPPER", "bad/name", "-bad", strings.Repeat("a", 64)} {
		if b, err := templates.GenerateInputs(r, namespace); !errors.Is(err, templates.ErrNamespace) || len(b) != 0 {
			t.Fatalf("invalid namespace %q: got %v", namespace, err)
		}
	}
}

func TestAskInputsRequireFullPatternMatch(t *testing.T) {
	r := inputRecord(t, `[{"name":"ack","required":true,"validation":{"pattern":"yes"}}]`)
	for _, value := range []string{"yes-no", "not-yes", "yes\n"} {
		if b, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Inputs: map[string]string{"ack": value}}); !errors.Is(err, templates.ErrInputPattern) || len(b) != 0 {
			t.Fatalf("partial ask-input match %q: got %v", value, err)
		}
	}
}

func TestOptionalInputRendersOnlyWhenGiven(t *testing.T) {
	dir := t.TempDir()
	manifest := "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app}\ndata:\n{{- if .Inputs.ca }}\n  ca: '{{ .Inputs.ca }}'\n{{- end }}\n  app: x\n"
	if err := os.WriteFile(filepath.Join(dir, "manifests.yaml"), []byte(manifest), 0600); err != nil {
		t.Fatal(err)
	}
	r := inputRecord(t, `[{"name":"ca","required":false,"validation":{"pattern":"[a-z]*"}}]`)
	r.Dir = dir
	for _, tc := range []struct {
		name   string
		inputs map[string]string
		want   bool
	}{
		{"omitted", nil, false},
		{"empty", map[string]string{"ca": ""}, false},
		{"given", map[string]string{"ca": "bundle"}, true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			out, err := templates.Render(r, templates.RenderOptions{Namespace: "test", Inputs: tc.inputs})
			if err != nil {
				t.Fatal(err)
			}
			if got := strings.Contains(string(out), "ca: 'bundle'"); got != tc.want {
				t.Fatalf("rendered CA = %v, want %v", got, tc.want)
			}
		})
	}
}

func TestTemplateGeneratesRandomValuesOnly(t *testing.T) {
	r := inputRecord(t, `[{"name":"address","generate":{"type":"clusterIP"},"secretRef":{"name":"app","key":"address"},"validation":{"pattern":".*"}}]`)
	if b, err := templates.GenerateInputs(r, "test"); err == nil || len(b) != 0 {
		t.Fatal("a template generated a clusterIP input")
	}
}

func TestRenderChecksRequiredInputPattern(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "manifests.yaml"), []byte("apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app}\n"), 0600); err != nil {
		t.Fatal(err)
	}
	r := &templates.Template{ID: "app"}
	if err := yaml.Unmarshal([]byte(`{"services":[{"name":"app"}],"inputs":[{"name":"region","description":"region name","required":true,"validation":{"pattern":"^eu-[a-z]+$"}}]}`), r); err != nil {
		t.Fatal(err)
	}
	r.Dir = dir
	opts := templates.RenderOptions{Namespace: "test", Inputs: map[string]string{}}
	if _, err := templates.Render(r, opts); !errors.Is(err, templates.ErrMissingInput) {
		t.Fatalf("missing input: got %v", err)
	}
	opts.Inputs["region"] = "no"
	if _, err := templates.Render(r, opts); !errors.Is(err, templates.ErrInputPattern) {
		t.Fatalf("invalid input: got %v", err)
	}
	opts.Inputs["region"] = "eu-west"
	if _, err := templates.Render(r, opts); err != nil {
		t.Fatal(err)
	}
}
