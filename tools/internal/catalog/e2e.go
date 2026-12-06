package catalog

import (
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"sync"
	"text/template"
	"time"

	"github.com/zeabur-oss/catalog/tools/internal/kubeobj"
	"k8s.io/apimachinery/pkg/apis/meta/v1/unstructured"
)

const smokeNamespace = "catalog-smoke"

// Tester installs components on the current kubectl context one at a time.
type Tester struct {
	Catalog   *Catalog
	Overrides map[string]map[string]string // test-only values per component and release
	Unready   map[string]bool              // components that cannot become ready without credentials
	// Test-only text replacements in manifests, per component and release.
	Replacements map[string]map[string]map[string]string
	// SkipSmoke maps a component and a smoke check to the reason e2e skips it.
	SkipSmoke map[string]map[string]string
	// Timings collects the phases of every Test, Quick and Install call.
	Timings Timings
	// shared is set by Share: Quick and Install keep components installed for later calls.
	shared *run
}

// Phase is how long one step of a test took.
type Phase struct {
	Name string
	Took time.Duration
}

// Timings lists phases in the order they ran.
type Timings []Phase

// Since adds the phase name that started at start.
func (ts *Timings) Since(name string, start time.Time) {
	*ts = append(*ts, Phase{name, time.Since(start).Round(time.Second)})
}

func (ts Timings) String() string {
	var b strings.Builder
	for i, p := range ts {
		if i > 0 {
			b.WriteString("  ")
		}
		fmt.Fprintf(&b, "%s %s", p.Name, p.Took)
	}
	return b.String()
}

// Result is the outcome for one component.
type Result struct {
	ID         string
	Pods       []PodUsage
	Unmeasured bool // installed without waiting; nothing ran long enough to measure
	Err        error
}

// run tracks one test so it can be undone in reverse order.
type run struct {
	undo          []func() error
	installed     map[string]bool         // component IDs
	releases      map[string]bool         // component/release with an undo step
	contributions map[string][]string     // component/release -> extra values
	e2e           map[string]ComponentE2E // expanded test data, by component
	s3            *S3                     // started for the first component whose test data uses it
}

func newRun() *run {
	return &run{installed: map[string]bool{}, releases: map[string]bool{}, contributions: map[string][]string{},
		e2e: map[string]ComponentE2E{}}
}

func kubectl(args ...string) (string, error) { return Kubectl(nil, args...) }

// Test installs id with its dependencies, measures and smoke tests it,
// uninstalls everything and fails on anything left behind.
func (t *Tester) Test(id string) (res Result) {
	res.ID = id
	order, err := t.Catalog.InstallOrder(ByID(id))
	if err != nil {
		res.Err = err
		return
	}
	before, err := inventory()
	if err != nil {
		res.Err = err
		return
	}
	r := newRun()
	phase := time.Now()
	defer func() {
		var errs []error
		start := time.Now()
		for _, undo := range slices.Backward(r.undo) {
			errs = append(errs, undo())
		}
		t.Timings.Since("uninstall", start)
		start = time.Now()
		after, err := inventory()
		errs = append(errs, err)
		added, claims, err := settleVolumes(addedSince(before, after))
		errs = append(errs, err)
		if left := residue(order, added, claims); len(left) > 0 {
			errs = append(errs, fmt.Errorf("left behind: %s", strings.Join(left, ", ")))
		}
		for _, e := range added { // clean up accepted leftovers for the next test
			kind, name, _ := strings.Cut(e, " ")
			ns, n, _ := strings.Cut(name, "/")
			kubectl("delete", kind, n, "--ignore-not-found", "--wait=false", "-n", cmp.Or(ns, "default"))
		}
		t.Timings.Since("residue", start)
		res.Err = errors.Join(res.Err, errors.Join(errs...))
	}()

	for _, c := range order {
		target := c.ID == id
		var existing map[string]bool
		if target {
			if len(order) > 1 {
				t.Timings.Since("dependencies", phase)
			}
			if existing, err = podNames(); err != nil {
				res.Err = err
				return
			}
			phase = time.Now()
		}
		if err := t.install(r, c); err != nil {
			res.Err = fmt.Errorf("install %s: %w", c.ID, err)
			return
		}
		if !target {
			continue
		}
		t.Timings.Since("install", phase)
		if t.Unready[id] {
			slog.Info("installed without credentials; not measured", "component", id)
			res.Unmeasured = true
			if err := t.smoke(c); err != nil {
				res.Err = fmt.Errorf("smoke: %w", err)
			}
			return res
		}
		slog.Info("installed; waiting for idle usage to settle", "component", id)
		start := time.Now()
		// Only new pods in the component's own namespaces are its cost.
		namespaces := map[string]bool{}
		for _, rel := range c.Releases {
			namespaces[rel.Namespace] = true
		}
		mine := func(ns, name string) bool { return namespaces[ns] && !existing[ns+"/"+name] }
		res.Pods, err = IdleUsage(mine)
		if err != nil {
			res.Err = err
			return
		}
		t.Timings.Since("settle", start)
		slog.Info("measured", "component", id, "workloads", len(res.Pods))
		if err := t.smoke(c); err != nil {
			res.Err = fmt.Errorf("smoke: %w", err)
			return
		}
	}
	return res
}

// Share makes later Quick and Install calls keep what they install, so the
// next call installs only what is missing. The caller deletes the cluster.
func (t *Tester) Share() { t.shared = newRun() }

// Quick installs id with the dependencies that are missing and smoke tests
// it. It needs Share. Then it uninstalls id, unless keep is set or id
// contributes values to another component. It does not measure or check
// residue.
func (t *Tester) Quick(id string, keep bool) error {
	r := t.shared
	order, err := t.Catalog.InstallOrder(ByID(id))
	if err != nil {
		return err
	}
	if r.installed[id] { // a dependency of an earlier test
		c, _ := t.Catalog.Get(id)
		return t.smoke(c)
	}
	phase := time.Now()
	for _, c := range order {
		if r.installed[c.ID] {
			continue
		}
		if c.ID != id {
			if err := t.install(r, c); err != nil {
				return fmt.Errorf("install %s: %w", c.ID, err)
			}
			continue
		}
		t.Timings.Since("dependencies", phase)
		mark := len(r.undo)
		start := time.Now()
		if err := t.install(r, c); err != nil {
			return fmt.Errorf("install %s: %w", c.ID, err)
		}
		t.Timings.Since("install", start)
		if err := t.smoke(c); err != nil {
			return fmt.Errorf("smoke: %w", err)
		}
		if keep || len(c.Contributes) > 0 {
			return nil
		}
		start = time.Now()
		var errs []error
		for _, undo := range slices.Backward(r.undo[mark:]) {
			errs = append(errs, undo())
		}
		r.undo = r.undo[:mark]
		delete(r.installed, id)
		for _, rel := range c.Releases {
			delete(r.releases, id+"/"+rel.Name)
		}
		t.Timings.Since("uninstall", start)
		return errors.Join(errs...)
	}
	return nil
}

// Install installs refs and their dependencies, and returns a function that
// uninstalls them. Templates use it to install what they require.
func (t *Tester) Install(refs []Ref) (uninstall func() error, err error) {
	start := time.Now()
	defer t.Timings.Since("dependencies", start)
	r := newRun()
	if t.shared != nil {
		r = t.shared
	}
	uninstall = func() error {
		if t.shared != nil {
			return nil
		}
		var errs []error
		for _, undo := range slices.Backward(r.undo) {
			errs = append(errs, undo())
		}
		return errors.Join(errs...)
	}
	order, err := t.Catalog.InstallOrder(refs)
	if err != nil {
		return uninstall, err
	}
	for _, c := range order {
		if r.installed[c.ID] {
			continue
		}
		if err := t.install(r, c); err != nil {
			return uninstall, fmt.Errorf("install %s: %w", c.ID, err)
		}
	}
	return uninstall, nil
}

// install installs a component's secrets and releases, then re-applies the
// releases it contributes values to.
func (t *Tester) install(r *run, c *Component) error {
	e2e, err := expandE2E(c.E2E, inputData{r})
	if err != nil {
		return fmt.Errorf("components/%s/e2e.yaml: %w", c.ID, err)
	}
	r.e2e[c.ID] = e2e
	if err := createSecrets(r, c, e2e); err != nil {
		return err
	}
	for _, rel := range c.Releases {
		if len(rel.SkipIfPresent) > 0 && !r.releases[c.ID+"/"+rel.Name] && crdsExist(rel.SkipIfPresent) {
			slog.Info("already present, skipped", "component", c.ID, "release", rel.Name)
			continue
		}
		if err := t.installRelease(r, c, rel); err != nil {
			return err
		}
	}
	r.installed[c.ID] = true
	for _, ct := range c.Contributes {
		key := ct.Target.Component + "/" + ct.Target.Release
		r.contributions[key] = append(r.contributions[key], string(ct.Values))
		if !r.installed[ct.Target.Component] {
			continue
		}
		target, _ := t.Catalog.Get(ct.Target.Component)
		rel, _ := target.Release(ct.Target.Release)
		slog.Info("adding contributed values", "component", c.ID, "target", key)
		if err := t.installRelease(r, target, rel); err != nil {
			return err
		}
	}
	return nil
}

func (t *Tester) installRelease(r *run, c *Component, rel Release) error {
	if err := ensureNamespace(r, rel.Namespace); err != nil {
		return err
	}
	key := c.ID + "/" + rel.Name
	if rel.Type != "helm" {
		manifest, err := releaseManifest(rel)
		if err != nil {
			return err
		}
		if manifest, err = replace(manifest, t.Replacements[c.ID][rel.Name]); err != nil {
			return fmt.Errorf("%s: %w", key, err)
		}
		slog.Info("applying", "component", c.ID, "release", rel.Name)
		if err := retry(3*time.Minute, func() error {
			_, err := Run(manifest, "kubectl", "apply", "--server-side", "--force-conflicts", "-f", "-")
			return err
		}); err != nil {
			return err
		}
		// The namespace is shared, so its default account goes with the
		// namespace, not with one component.
		if !r.releases[key] && !rel.IsDefaultAccount() {
			r.releases[key] = true
			r.undo = append(r.undo, func() error {
				_, err := Run(manifest, "kubectl", "delete", "-f", "-", "--ignore-not-found", "--wait", "--timeout=5m")
				return err
			})
		}
		return waitReady(manifest, rel.Namespace)
	}

	chart, err := pull(rel)
	if err != nil {
		return err
	}
	vals, err := c.values(rel)
	if err != nil {
		return err
	}
	docs := []map[string]any{vals}
	for _, extra := range r.contributions[key] {
		m, err := ParseValues(extra)
		if err != nil {
			return err
		}
		docs = append(docs, m)
	}
	// The test data stands for the person's layer, which helm-controller merges after the
	// catalog's; the kind-only overrides go last.
	if e2e, ok := r.e2e[c.ID].Values[rel.Name]; ok {
		docs = append(docs, e2e)
	}
	m, err := ParseValues(t.Overrides[c.ID][rel.Name])
	if err != nil {
		return err
	}
	docs = append(docs, m)
	files, cleanup, err := valuesFiles(docs...)
	if err != nil {
		return err
	}
	defer cleanup()
	slog.Info("helm upgrade --install", "component", c.ID, "release", rel.Name, "chart", rel.Chart, "version", rel.Version)
	args := []string{"upgrade", "--install", rel.HelmName(), chart, "--namespace", rel.Namespace}
	if !t.Unready[c.ID] { // its workloads crash without real credentials
		args = append(args, "--wait", "--timeout", "10m")
	}
	args = append(args, files...)
	if _, err := Run(nil, "helm", args...); err != nil {
		return err
	}
	if !r.releases[key] {
		r.releases[key] = true
		r.undo = append(r.undo, func() error {
			_, err := Run(nil, "helm", "uninstall", rel.HelmName(), "--namespace", rel.Namespace, "--wait", "--timeout", "10m")
			return err
		})
	}
	return nil
}

// replace applies test-only replacements to a manifest, in key order. A
// replacement that matches nothing fails, so it cannot go stale unnoticed.
func replace(manifest []byte, replacements map[string]string) ([]byte, error) {
	out := string(manifest)
	for _, old := range slices.Sorted(maps.Keys(replacements)) {
		if !strings.Contains(out, old) {
			return nil, fmt.Errorf("replacement %q matches nothing", old)
		}
		out = strings.ReplaceAll(out, old, replacements[old])
	}
	return []byte(out), nil
}

// expandE2E returns e with each text executed as a text/template with data.
func expandE2E(e ComponentE2E, data any) (ComponentE2E, error) {
	out := ComponentE2E{Values: map[string]map[string]any{}, Secrets: map[string]map[string]string{}}
	for rel, vals := range e.Values {
		v, err := expandValue(vals, data)
		if err != nil {
			return out, fmt.Errorf("values.%s: %w", rel, err)
		}
		out.Values[rel] = v.(map[string]any)
	}
	for name, keys := range e.Secrets {
		out.Secrets[name] = map[string]string{}
		for key, text := range keys {
			v, err := expandText(text, data)
			if err != nil {
				return out, fmt.Errorf("secrets.%s.%s: %w", name, key, err)
			}
			out.Secrets[name][key] = v
		}
	}
	return out, nil
}

// expandValue executes every text in v as a text/template with data.
func expandValue(v any, data any) (any, error) {
	switch n := v.(type) {
	case string:
		return expandText(n, data)
	case map[string]any:
		out := make(map[string]any, len(n))
		for k, item := range n {
			e, err := expandValue(item, data)
			if err != nil {
				return nil, err
			}
			out[k] = e
		}
		return out, nil
	case []any:
		out := make([]any, len(n))
		for i, item := range n {
			e, err := expandValue(item, data)
			if err != nil {
				return nil, err
			}
			out[i] = e
		}
		return out, nil
	}
	return v, nil
}

func expandText(text string, data any) (string, error) {
	tmpl, err := template.New("").Option("missingkey=error").Parse(text)
	if err != nil {
		return "", err
	}
	var b strings.Builder
	if err := tmpl.Execute(&b, data); err != nil {
		return "", err
	}
	return b.String(), nil
}

// inputData is what the test data templates see.
type inputData struct{ r *run }

// S3 starts the run's S3 store the first time a template uses it.
func (d inputData) S3() (*S3, error) {
	if d.r.s3 == nil {
		s3, stop, err := StartS3()
		if err != nil {
			return nil, fmt.Errorf("start the S3 store: %w", err)
		}
		d.r.s3 = s3
		d.r.undo = append(d.r.undo, stop)
	}
	return d.r.s3, nil
}

// createSecrets creates the Secrets of c, one per name, with every key: the test value, else a
// generated value, else empty. Existing Secrets are kept.
func createSecrets(r *run, c *Component, e2e ComponentE2E) error {
	keys := map[SecretRef][]string{} // Key unset: one entry per Secret
	for _, s := range c.Secrets {
		value, ok := e2e.Secrets[s.Secret.Name][s.Secret.Key]
		if !ok && s.Generate != nil && s.Generate.Type == GenerateRandom {
			value = s.Generate.Random()
		}
		ref := SecretRef{Name: s.Secret.Name, Namespace: s.Secret.Namespace}
		keys[ref] = append(keys[ref], "--from-literal="+s.Secret.Key+"="+value)
	}
	for ref, literals := range keys {
		if _, err := kubectl("-n", ref.Namespace, "get", "secret", ref.Name); err == nil {
			continue
		}
		if err := ensureNamespace(r, ref.Namespace); err != nil {
			return err
		}
		if _, err := kubectl(append([]string{"-n", ref.Namespace, "create", "secret", "generic", ref.Name}, literals...)...); err != nil {
			return err
		}
		r.undo = append(r.undo, func() error {
			_, err := kubectl("-n", ref.Namespace, "delete", "secret", ref.Name, "--ignore-not-found")
			return err
		})
	}
	return nil
}

// DeleteNamespace deletes the objects of manifests in the foreground, then ns. An object without a
// namespace is in ns. The namespace controller waits half the longest grace period of a remaining
// pod before it looks again, and a CloudNativePG instance pod has 1800s. Foreground deletion waits
// for the pods.
func DeleteNamespace(ns string, manifests ...[]byte) error {
	var items []*unstructured.Unstructured
	var errs []error
	for _, m := range manifests {
		objs, err := kubeobj.Decode(m)
		errs = append(errs, err)
		for _, o := range objs {
			if o.GetKind() == "Namespace" {
				continue
			}
			// kubectl refuses an object in another namespace than -n, so each object names its own.
			if o.GetNamespace() == "" {
				o.SetNamespace(ns)
			}
			items = append(items, o)
		}
	}
	if len(items) > 0 {
		list, err := json.Marshal(map[string]any{"apiVersion": "v1", "kind": "List", "items": items})
		if err == nil {
			_, err = Kubectl(list, "delete", "-f", "-", "--ignore-not-found", "--cascade=foreground", "--wait", "--timeout=5m")
		}
		errs = append(errs, err)
	}
	_, err := kubectl("delete", "namespace", ns, "--ignore-not-found", "--wait", "--timeout=5m")
	return errors.Join(append(errs, err)...)
}

func ensureNamespace(r *run, ns string) error {
	if _, err := kubectl("get", "namespace", ns); err == nil {
		return nil
	}
	if _, err := kubectl("create", "namespace", ns); err != nil {
		return err
	}
	r.undo = append(r.undo, func() error {
		_, err := kubectl("delete", "namespace", ns, "--ignore-not-found", "--wait", "--timeout=10m")
		return err
	})
	return nil
}

func crdsExist(crds []string) bool {
	_, err := kubectl(append([]string{"get", "crd"}, crds...)...)
	return err == nil
}

// installedKinds are the kinds that an install waits for.
var installedKinds = append([]string{"CustomResourceDefinition"}, WorkloadKinds...)

// waitReady waits for a manifest's CRDs and workloads.
func waitReady(manifest []byte, defaultNS string) error {
	objs, err := kubeobj.Decode(manifest)
	if err != nil {
		return err
	}
	var targets []Target
	for _, o := range objs {
		// Other objects can depend on the outside, such as an ACME issuer on Let's Encrypt, and a
		// smoke check waits for what it needs. Helm runs its hooks itself.
		if _, hook := o.GetAnnotations()["helm.sh/hook"]; hook || !slices.Contains(installedKinds, o.GetKind()) {
			continue
		}
		gk := o.GroupVersionKind().GroupKind()
		targets = append(targets, Target{Resource: strings.TrimSuffix(gk.Kind+"."+gk.Group, "."), Namespace: cmp.Or(o.GetNamespace(), defaultNS), Name: o.GetName()})
	}
	if err := WaitReady(kubectl, 10*time.Minute, targets...); err != nil {
		return fmt.Errorf("%w%s", err, Diagnose(kubectl, defaultNS))
	}
	return nil
}

// CheckSkipSmoke fails when SkipSmoke names a component or a smoke check that
// does not exist, so a skip cannot go stale unnoticed.
func (t *Tester) CheckSkipSmoke() error {
	for id, checks := range t.SkipSmoke {
		c, ok := t.Catalog.Get(id)
		if !ok {
			return fmt.Errorf("skipSmoke: unknown component %q", id)
		}
		for name := range checks {
			if !slices.ContainsFunc(c.E2E.Smoke, func(s Smoke) bool { return s.Name == name }) {
				return fmt.Errorf("skipSmoke: %s has no smoke check %q", id, name)
			}
		}
	}
	return nil
}

// smoke runs the health checks of c, then its smoke checks.
func (t *Tester) smoke(c *Component) (err error) {
	if len(c.Health) == 0 && len(c.E2E.Smoke) == 0 {
		return nil
	}
	defer t.Timings.Since("smoke", time.Now())
	for _, h := range c.Health {
		slog.Info("health", "component", c.ID, "check", h.Name)
		// A check describes an installed component at rest. Right after
		// install, the objects it waits for may not exist yet.
		w, err := h.Wait()
		if err == nil {
			err = w.Run(kubectl, "", h.Timeout)
		}
		if err != nil {
			return fmt.Errorf("health %s: %w", h.Name, err)
		}
	}
	if len(c.E2E.Smoke) == 0 {
		return nil
	}
	if _, err := kubectl("create", "namespace", smokeNamespace); err != nil {
		return err
	}
	var applied [][]byte
	defer func() { err = errors.Join(err, DeleteNamespace(smokeNamespace, applied...)) }()
	for _, s := range c.E2E.Smoke {
		if reason, ok := t.SkipSmoke[c.ID][s.Name]; ok {
			slog.Warn("smoke skipped", "component", c.ID, "check", s.Name, "reason", reason)
			continue
		}
		slog.Info("smoke", "component", c.ID, "check", s.Name)
		if s.Manifest != "" {
			applied = append(applied, []byte(s.Manifest))
			if err := retry(2*time.Minute, func() error {
				_, err := Run([]byte(s.Manifest), "kubectl", "apply", "-f", "-")
				return err
			}); err != nil {
				return fmt.Errorf("%s: %w", s.Name, err)
			}
		}
		for _, w := range s.Wait {
			if err := w.Run(kubectl, "", cmp.Or(s.Timeout, "180s")); err != nil {
				object, ns := w.Describe("")
				return fmt.Errorf("%s: %w%s", s.Name, err, Diagnose(kubectl, ns, object...))
			}
		}
	}
	return nil
}

// retry runs f every 5s until it succeeds or timeout passes; webhooks often
// need a moment after their Deployment is ready.
func retry(timeout time.Duration, f func() error) error {
	deadline := time.Now().Add(timeout)
	for {
		err := f()
		if err == nil || time.Now().After(deadline) {
			return err
		}
		time.Sleep(5 * time.Second)
	}
}

// IdleUsage samples the working set (MiB) and CPU (millicores) of matching
// pods every 10s from the kubelet summary API. When the total of the last five
// samples is stable, or after 3 minutes, it returns one row per workload: the
// median over the workload's pods of each pod's median over those samples.
// The total is stable when memory is within 5% and CPU within 10m or 25%.
func IdleUsage(match func(ns, name string) bool) ([]PodUsage, error) {
	const window = 5
	var samples []map[string]podSample
	var mems, cpus []float64
	deadline := time.Now().Add(3 * time.Minute)
	for {
		s, err := podUsage(match)
		if err != nil {
			return nil, err
		}
		var m, c float64
		for _, p := range s {
			m, c = m+p.mem, c+p.cpu
		}
		samples, mems, cpus = append(samples, s), append(mems, m), append(cpus, c)
		if len(mems) >= window {
			mem, memSpread := medianSpread(mems[len(mems)-window:])
			cpu, cpuSpread := medianSpread(cpus[len(cpus)-window:])
			if memSpread <= 0.05*mem && cpuSpread <= max(10, 0.25*cpu) || time.Now().After(deadline) {
				break
			}
		}
		time.Sleep(10 * time.Second)
	}
	// A pod replaced during the window is gone from the cluster list below,
	// so only the pods of the last sample count.
	memories, cpuUse := map[string][]float64{}, map[string][]float64{}
	for _, s := range samples[len(samples)-min(window, len(samples)):] {
		for key, p := range s {
			if _, alive := samples[len(samples)-1][key]; alive {
				memories[key], cpuUse[key] = append(memories[key], p.mem), append(cpuUse[key], p.cpu)
			}
		}
	}
	perPod := map[string]podSample{}
	for key := range memories {
		mem, _ := medianSpread(memories[key])
		cpu, _ := medianSpread(cpuUse[key])
		perPod[key] = podSample{mem, cpu}
	}
	list, err := kubectl("get", "pods,replicasets,jobs", "-A", "-o", "json")
	if err != nil {
		return nil, err
	}
	workloads, err := Workloads([]byte(list))
	if err != nil {
		return nil, err
	}
	return foldPods(perPod, workloads), nil
}

func medianSpread(samples []float64) (median, spread float64) {
	s := slices.Sorted(slices.Values(samples))
	return s[len(s)/2], s[len(s)-1] - s[0]
}

// podUsage returns the usage of each matching pod, keyed "namespace/name".
func podUsage(match func(ns, name string) bool) (map[string]podSample, error) {
	nodes, err := kubectl("get", "nodes", "-o", "jsonpath={.items[*].metadata.name}")
	if err != nil {
		return nil, err
	}
	out := map[string]podSample{}
	for _, node := range strings.Fields(nodes) {
		raw, err := kubectl("get", "--raw", "/api/v1/nodes/"+node+"/proxy/stats/summary")
		if err != nil {
			return nil, err
		}
		var s struct {
			Pods []struct {
				PodRef struct{ Namespace, Name string }
				Memory struct{ WorkingSetBytes float64 }
				CPU    struct{ UsageNanoCores float64 }
			}
		}
		if err := json.Unmarshal([]byte(raw), &s); err != nil {
			return nil, err
		}
		for _, p := range s.Pods {
			if match(p.PodRef.Namespace, p.PodRef.Name) {
				out[p.PodRef.Namespace+"/"+p.PodRef.Name] = podSample{p.Memory.WorkingSetBytes / (1 << 20), p.CPU.UsageNanoCores / 1e6}
			}
		}
	}
	return out, nil
}

// podNames returns "namespace/name" for every pod. Names, not UIDs: the
// kubelet reports static pods under a UID the API server never shows.
func podNames() (map[string]bool, error) {
	out, err := kubectl("get", "pods", "-A", "-o", `jsonpath={range .items[*]}{.metadata.namespace}/{.metadata.name}{" "}{end}`)
	names := map[string]bool{}
	for _, n := range strings.Fields(out) {
		names[n] = true
	}
	return names, err
}

// ignored lists the resources that churn on their own or belong to tracked
// objects. K3s and RKE2 record each scheduled etcd snapshot (every 12 hours by
// default) as an ETCDSnapshotFile.
var ignored = []string{
	"events", "events.events.k8s.io", "leases.coordination.k8s.io", "endpoints",
	"endpointslices.discovery.k8s.io", "pods", "replicasets.apps", "controllerrevisions.apps",
	"jobs.batch", "componentstatuses", "certificatesigningrequests.certificates.k8s.io",
	"nodes.metrics.k8s.io", "pods.metrics.k8s.io", "selfsubjectreviews.authentication.k8s.io",
	"etcdsnapshotfiles.k3s.cattle.io",
}

// inventory lists every object in the cluster as "resource namespace/name".
func inventory() (map[string]bool, error) {
	out, err := kubectl("api-resources", "--verbs=list", "-o", "name")
	if out == "" { // a down aggregated API fails the command but the rest still prints
		return nil, err
	}
	inv := map[string]bool{}
	var mu sync.Mutex
	var wg sync.WaitGroup
	sem := make(chan struct{}, 8)
	for _, res := range strings.Fields(out) {
		if slices.Contains(ignored, res) {
			continue
		}
		wg.Go(func() {
			sem <- struct{}{}
			defer func() { <-sem }()
			list, err := kubectl("get", res, "-A", "--ignore-not-found",
				"-o", `jsonpath={range .items[*]}{.metadata.namespace}/{.metadata.name}{"\n"}{end}`)
			if err != nil {
				return // the API went away with its CRD
			}
			mu.Lock()
			defer mu.Unlock()
			for _, line := range strings.Fields(list) {
				inv[res+" "+line] = true
			}
		})
	}
	wg.Wait()
	return inv, nil
}

func addedSince(before, after map[string]bool) []string {
	var out []string
	for e := range after {
		if !before[e] {
			out = append(out, e)
		}
	}
	slices.Sort(out)
	return out
}

// settleVolumes waits for the provisioner to delete the PersistentVolumes in
// added whose claim is gone and whose reclaim policy is Delete, and drops
// them from added. It maps every other volume to the claim it was bound to,
// as "persistentvolumeclaims namespace/name": a volume that its StorageClass
// retains (KubeSolo's local-path does) outlives its claim by design, with
// the claim's data.
func settleVolumes(added []string) (kept []string, claims map[string]string, err error) {
	claims = map[string]string{}
	var errs []error
	for _, e := range added {
		name, ok := strings.CutPrefix(e, "persistentvolumes /")
		if !ok {
			kept = append(kept, e)
			continue
		}
		out, err := kubectl("get", "persistentvolume", name, "--ignore-not-found", "-o",
			`jsonpath={.spec.persistentVolumeReclaimPolicy} {.status.phase} {.spec.claimRef.namespace}/{.spec.claimRef.name}`)
		if err != nil {
			errs = append(errs, err)
			kept = append(kept, e)
			continue
		}
		f := strings.Fields(out)
		if len(f) == 0 { // deleted since the inventory
			continue
		}
		if len(f) == 3 && f[0] == "Delete" && f[1] == "Released" {
			if _, err := kubectl("wait", "--for=delete", "persistentvolume/"+name, "--timeout=2m"); err == nil {
				continue
			}
		}
		kept = append(kept, e)
		if len(f) == 3 && f[2] != "/" {
			claims[e] = "persistentvolumeclaims " + f[2]
		}
	}
	return kept, claims, errors.Join(errs...)
}

// residue drops declared leftovers from what an uninstall left behind. Kept
// CRDs also keep their objects and API registrations. claims maps a
// PersistentVolume to its claim: a volume is left behind with its claim's
// data, so it is declared when its claim is.
func residue(order []*Component, added []string, claims map[string]string) []string {
	allowed := map[string]bool{}
	for _, c := range order {
		for _, l := range c.Leftovers {
			allowed[l] = true
		}
	}
	var groups []string
	for _, e := range added {
		if crd, ok := strings.CutPrefix(e, "customresourcedefinitions.apiextensions.k8s.io /"); ok && allowed["customresourcedefinitions"] {
			_, group, _ := strings.Cut(crd, ".")
			groups = append(groups, "."+group)
		}
	}
	keptGroup := func(s string) bool {
		return slices.ContainsFunc(groups, func(g string) bool { return strings.HasSuffix(s, g) })
	}
	var out []string
	for _, e := range added {
		res, name, _ := strings.Cut(cmp.Or(claims[e], e), " ")
		short, _, _ := strings.Cut(res, ".")
		_, obj, _ := strings.Cut(name, "/")
		if allowed[short] || allowed[short+"/"+obj] || keptGroup(res) ||
			res == "apiservices.apiregistration.k8s.io" && keptGroup(obj) {
			continue
		}
		out = append(out, e)
	}
	return out
}
