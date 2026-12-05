package catalog

import (
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func TestResidueVolumeFollowsClaim(t *testing.T) {
	added := []string{"persistentvolumes /pvc-1", "persistentvolumes /pvc-2", "persistentvolumes /pvc-3"}
	claims := map[string]string{
		"persistentvolumes /pvc-1": "persistentvolumeclaims zot/zot-pvc-zot-0",
		"persistentvolumes /pvc-2": "persistentvolumeclaims other/data",
	}
	keepsClaims := []*Component{{Leftovers: []string{"persistentvolumeclaims"}}}
	if got, want := residue(keepsClaims, added, claims), []string{"persistentvolumes /pvc-3"}; !slices.Equal(got, want) {
		t.Errorf("claims kept: residue = %q, want %q", got, want)
	}
	keepsNothing := []*Component{{}}
	if got := residue(keepsNothing, added, claims); !slices.Equal(got, added) {
		t.Errorf("nothing kept: residue = %q, want %q", got, added)
	}
}

func TestSharedDefaultAccountSurvivesOneComponentsUndo(t *testing.T) {
	dir := t.TempDir()
	log := filepath.Join(dir, "calls")
	// kubectl get answers with an object that is ready: the install waits for what it applied.
	script := "#!/bin/sh\necho \"$@\" >> " + log + "\ncat >> " + log + "\n" +
		"[ \"$1\" = get ] && echo '{\"apiVersion\": \"v1\", \"kind\": \"ConfigMap\", \"metadata\": {\"name\": \"x\"}}'\nexit 0\n"
	if err := os.WriteFile(filepath.Join(dir, "kubectl"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+":"+os.Getenv("PATH"))

	cat := &Catalog{}
	tester := &Tester{Catalog: cat}
	var comps []*Component
	for _, id := range []string{"autoscaling/keda", "autoscaling/keda-http"} {
		c := &Component{ID: id, Releases: []Release{{Name: "app-" + path.Base(id), Namespace: "keda", Manifests: "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: x\n"}}}
		c.addDefaultAccounts()
		comps = append(comps, c)
	}
	r := newRun()
	for _, c := range comps {
		if err := tester.install(r, c); err != nil {
			t.Fatal(err)
		}
	}
	os.Remove(log)
	for _, u := range r.undo {
		u()
	}
	data, _ := os.ReadFile(log)
	if strings.Contains(string(data), "ServiceAccount") {
		t.Errorf("a component's undo touched the shared account: %s", data)
	}
	for _, c := range comps {
		if r.releases[c.ID+"/default-account-keda"] {
			t.Errorf("%s registered the shared account for removal", c.ID)
		}
	}
}

func TestSmokeFailureShowsWhyTheWaitedObjectIsNotReady(t *testing.T) {
	dir := t.TempDir()
	script := `#!/bin/sh
case "$*" in
wait*) echo "timed out waiting for the condition" >&2; exit 1 ;;
"get mariadb"*) echo '{"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "smoke"}}' ;;
*describe*) echo "Warning  FailedMount  pvc smoke-storage not bound" ;;
*"get pods"*) echo "smoke-0  0/1  Pending" ;;
*"get events"*) echo "Warning  FailedScheduling  0/1 nodes are available" ;;
esac
`
	if err := os.WriteFile(filepath.Join(dir, "kubectl"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+":"+os.Getenv("PATH"))

	tester := &Tester{}
	c := &Component{ID: "databases/x", E2E: ComponentE2E{Smoke: []Smoke{{
		Name: "standalone",
		Wait: []Wait{{Resource: "mariadb/smoke", Namespace: "catalog-smoke", Condition: "condition=Ready"}},
	}}}}
	err := tester.smoke(c)
	if err == nil {
		t.Fatal("smoke passed although the wait timed out")
	}
	for _, want := range []string{"FailedMount", "smoke-0  0/1  Pending", "FailedScheduling"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("error does not show %q: %v", want, err)
		}
	}
}

func TestSkipSmokeNamesExistingChecks(t *testing.T) {
	c := &Component{ID: "a/b", E2E: ComponentE2E{Smoke: []Smoke{{Name: "ok"}}}}
	cat := &Catalog{Components: []*Component{c}}
	tt := &Tester{Catalog: cat, SkipSmoke: map[string]map[string]string{"a/b": {"ok": "why"}}}
	if err := tt.CheckSkipSmoke(); err != nil {
		t.Errorf("existing check: %v", err)
	}
	tt.SkipSmoke["a/b"]["gone"] = "why"
	if err := tt.CheckSkipSmoke(); err == nil {
		t.Error("unknown check passed")
	}
	tt.SkipSmoke = map[string]map[string]string{"x/y": {"ok": "why"}}
	if err := tt.CheckSkipSmoke(); err == nil {
		t.Error("unknown component passed")
	}
}

func TestInstallWaitsForWorkloadsAndCRDsOnly(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "kubectl"), []byte("#!/bin/sh\necho \"cannot reach the cluster\" >&2\nexit 1\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+":"+os.Getenv("PATH"))
	issuer := "apiVersion: cert-manager.io/v1\nkind: ClusterIssuer\nmetadata: {name: letsencrypt}\nspec: {acme: {}}\n"
	if err := waitReady([]byte(issuer), "cert-manager"); err != nil {
		t.Errorf("the install waited for an issuer that needs Let's Encrypt: %v", err)
	}
}

func TestSmokeDeletesItsObjectsBeforeTheNamespace(t *testing.T) {
	dir := t.TempDir()
	log := filepath.Join(dir, "calls")
	script := "#!/bin/sh\necho \"$@\" >> " + log + "\n[ \"$1\" = delete ] && cat >> " + log + "\nexit 0\n"
	if err := os.WriteFile(filepath.Join(dir, "kubectl"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir+":"+os.Getenv("PATH"))

	manifest := "apiVersion: v1\nkind: Namespace\nmetadata: {name: catalog-smoke}\n---\n" +
		"apiVersion: postgresql.cnpg.io/v1\nkind: Cluster\nmetadata: {name: smoke, namespace: catalog-smoke}\n"
	// keel's smoke check runs its Job in the release namespace.
	other := "apiVersion: batch/v1\nkind: Job\nmetadata: {name: webhook, namespace: keel}\n---\n" +
		"apiVersion: v1\nkind: ConfigMap\nmetadata: {name: unnamed}\n"
	c := &Component{ID: "cloudnative-pg", E2E: ComponentE2E{Smoke: []Smoke{
		{Name: "one-instance-cluster", Manifest: manifest},
		{Name: "other-namespace", Manifest: other},
	}}}
	if err := (&Tester{}).smoke(c); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(log)
	calls := string(data)
	objects := strings.Index(calls, "delete -f - --ignore-not-found --cascade=foreground")
	namespace := strings.Index(calls, "delete namespace catalog-smoke")
	if objects < 0 || namespace < objects {
		t.Fatalf("want the objects deleted in the foreground before the namespace, got:\n%s", calls)
	}
	deleted := calls[objects:namespace]
	if !strings.Contains(deleted, `"kind":"Cluster"`) || strings.Contains(deleted, `"kind":"Namespace"`) {
		t.Errorf("want the Cluster deleted and the Namespace left to its own delete, got:\n%s", deleted)
	}
	for _, want := range []string{`"name":"webhook","namespace":"keel"`, `"name":"unnamed","namespace":"catalog-smoke"`} {
		if !strings.Contains(deleted, want) {
			t.Errorf("want %s in the delete, got:\n%s", want, deleted)
		}
	}
}
