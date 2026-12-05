// Package catalog loads, checks, renders and tests the component catalog.
package catalog

import (
	"bytes"
	"cmp"
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"

	"go.yaml.in/yaml/v4"
	metav1 "k8s.io/apimachinery/pkg/apis/meta/v1"
)

// Component is one upstream, at components/<id>/component.yaml. A cluster administrator installs it.
type Component struct {
	ID         string   `yaml:"-" json:"-"`
	APIVersion string   `yaml:"apiVersion"`
	Kind       string   `yaml:"kind"`
	Metadata   Metadata `yaml:"metadata"`
	// Distributions it runs on and e2e tests it on, of k3s, rke2 and kubesolo. kind tests it
	// regardless. A reader ignores a value it does not know.
	Distributions []string `yaml:"distributions"`
	// The Kubernetes versions it supports, as a SemVer range like Helm's Chart.yaml kubeVersion:
	// the strictest kubeVersion of its charts, else the oldest version that config/kubernetes.yaml
	// renders. Every version that config/kubernetes.yaml renders or tests on must be in it.
	KubeVersion string `yaml:"kubeVersion"`
	// Keeps state in volumes; uninstalling loses data.
	PersistsData bool `yaml:"persistsData"`
	// Components installed first.
	Requires []Ref `yaml:"requires"`
	// Secret keys that a person gives or the installer generates, created before install.
	Secrets []Secret `yaml:"secrets"`
	// Test data from components/<id>/e2e.yaml; never published.
	E2E ComponentE2E `yaml:"-"`
	// Installed in order.
	Releases []Release `yaml:"releases"`
	// What it offers other software in the cluster.
	Provides *Provides `yaml:"provides"`
	// CRDs of detection.crds whose objects the component writes itself, so they don't mean anyone
	// uses it.
	InternalCRDs []string   `yaml:"internalCRDs"`
	Resources    *Resources `yaml:"resources"`
	// Standard NetworkPolicy objects in its namespaces, for installers that block incoming traffic
	// to each namespace by default: applied before the releases, they admit the traffic the
	// component needs from elsewhere.
	NetworkPolicies string `yaml:"networkPolicies"`
	// Values this component adds to another component's release.
	Contributes []Contribution `yaml:"contributes"`
	Detection   Detection      `yaml:"detection"`
	Security    Security       `yaml:"security"`
	// Read-only checks that an installer runs on an installed cluster.
	// Each is one `kubectl wait` and applies nothing. e2e runs them after install, before smoke.
	Health []Health `yaml:"health"`
	// Extra e2e checks after install. They may apply objects in catalog-smoke, so only e2e runs
	// them. Read-only checks go in health.
	Smoke []Smoke `yaml:"smoke"`
	// What the upstream keeps on uninstall: a kind (customresourcedefinitions) or
	// <resource>/<name>.
	Leftovers []string `yaml:"leftovers"`

	Path string `yaml:"-" json:"-"` // components/<id>/component.yaml, relative to the repository root
}

// Dir is the directory of c: its component.yaml and READMEs.
func (c *Component) Dir() string { return path.Dir(c.Path) }

// Metadata is a component's name and summary.
type Metadata struct {
	// Name for people.
	Name string `yaml:"name"`
	// What it gives the cluster, in one plain sentence for people choosing components.
	Summary string         `yaml:"summary"`
	Locales SummaryLocales `yaml:"locales"`
	// SPDX expression; every identifier must be OSI-approved, or listed under optInOnly in
	// config/licenses.yaml.
	License string `yaml:"license"`
	// The URL of the text of each LicenseRef- licence in License, by its id.
	LicenseURLs map[string]string `yaml:"licenseUrls,omitempty"`
	Homepage    string            `yaml:"homepage"`
}

// Security is what a component's RBAC lets it do and what its namespaces must allow.
type Security struct {
	// What its RBAC lets it do.
	Summary string `yaml:"summary"`
	// The Pod Security Standard level its namespaces need.
	PodSecurity string `yaml:"podSecurity"`
}

// Ref is a component by id, or a capability: the first component in id order that provides it.
type Ref struct {
	Component  string `yaml:"component" json:"component,omitempty"`
	Capability string `yaml:"capability" json:"capability,omitempty"`
}

// ByID returns a ref to each component ID.
func ByID(ids ...string) []Ref {
	var out []Ref
	for _, id := range ids {
		out = append(out, Ref{Component: id})
	}
	return out
}

// ReleaseRef is the release of another component that receives the values.
type ReleaseRef struct {
	Component string `yaml:"component"`
	Release   string `yaml:"release"`
}

// Provides is what a component offers other software in the cluster.
type Provides struct {
	// The capability it offers, such as logs. A requires entry {capability: <name>} installs one
	// component that offers it.
	Capability string    `yaml:"capability"`
	Registry   *Registry `yaml:"registry"`
}

// Capability is the capability the component provides, or "".
func (c *Component) Capability() string {
	if c.Provides == nil {
		return ""
	}
	return c.Provides.Capability
}

// Registry is an OCI registry in the cluster that nodes pull from.
type Registry struct {
	// host:port that images name.
	Host string `yaml:"host"`
	// The CA that signs its serving certificate.
	CA SecretRef `yaml:"caSecretRef"`
}

// Resources is what a component needs beyond its measured idle use.
type Resources struct {
	// Each kind of work the component does, such as a build. Names are unique.
	Work []Work `yaml:"work"`
}

// Work is one kind of work a component does, such as a build.
type Work struct {
	Name string `yaml:"name"`
	// Resource requests of each pod doing one unit of work, for pods that no render shows, such as
	// a build pod.
	Requests Quantities `yaml:"requests"`
	// Resource limits of each pod doing one unit of work.
	Limits Quantities `yaml:"limits"`
	// What one unit of work uses on top of the component's idle use.
	Use Quantities `yaml:"use"`
}

// Release is one install step of a component.
type Release struct {
	Name string `yaml:"name"`
	// helm: a chart. manifest: files downloaded from urls. inline: the objects in manifests.
	Type      string `yaml:"type"`
	Namespace string `yaml:"namespace"`
	// Helm release name; defaults to name.
	ReleaseName string `yaml:"releaseName"`
	// Skip when these CRDs already exist.
	SkipIfPresent []string `yaml:"skipIfPresent"`
	// oci://registry/path/chart, or a chart name with repo.
	Chart string `yaml:"chart"`
	// HTTP chart repository.
	Repo string `yaml:"repo"`
	// Manifest URLs; {version} is replaced.
	URLs    []string `yaml:"urls"`
	Version string   `yaml:"version"`
	// The chart at version: for an oci:// chart, its OCI manifest digest; for a chart in an HTTP
	// repository, the SHA-256 of the chart archive, as the repository's index.yaml records it.
	ChartDigest string `yaml:"chartDigest"`
	// The SHA-256 of each file in urls, in the same order.
	URLDigests []string `yaml:"urlDigests"`
	// Images, without tag, that the chart cannot pin by digest. A comment says why.
	Unpinned []string `yaml:"unpinnedImages"`
	// Objects applied as written.
	Manifests string `yaml:"manifests"`
	// A mapping of Helm values. Every value needs a comment saying why.
	Values ValuesDoc `yaml:"values"`
}

// Secret is a Secret key that a person gives (required) or the installer generates.
type Secret struct {
	Secret      SecretRef `yaml:"secretRef"`
	Description string    `yaml:"description"`
	Required    bool      `yaml:"required"`
	Generate    *Generate `yaml:"generate"`
}

// ComponentE2E is the test data of a component, from components/<id>/e2e.yaml. Each text in it
// is a text/template with .S3.
type ComponentE2E struct {
	// Values merged over each chart release's values, by release name, as a person's layer is.
	Values map[string]map[string]any `yaml:"values"`
	// The value of each Secret key, by Secret name, then key.
	Secrets map[string]map[string]string `yaml:"secrets"`
}

// SecretRef is a key of a Secret.
type SecretRef struct {
	Name      string `yaml:"name"`
	Key       string `yaml:"key"`
	Namespace string `yaml:"namespace"`
}

// Contribution is values that a component adds to a release of another component.
type Contribution struct {
	Target ReleaseRef `yaml:"target"`
	// A mapping of Helm values. Every value needs a comment saying why.
	Values ValuesDoc `yaml:"values"`
}

// ValuesDoc is a mapping of Helm values in a component file, kept as YAML text.
type ValuesDoc string

// UnmarshalYAML keeps the mapping as YAML text.
func (d *ValuesDoc) UnmarshalYAML(node *yaml.Node) error {
	if node.Kind != yaml.MappingNode {
		return fmt.Errorf("line %d: values are no mapping", node.Line)
	}
	out, err := yaml.Marshal(node)
	if err != nil {
		return err
	}
	*d = ValuesDoc(out)
	return nil
}

// Detection is how to recognise an existing installation.
type Detection struct {
	CRDs               []string `yaml:"crds"`
	APIServices        []string `yaml:"apiServices"`
	GatewayControllers []string `yaml:"gatewayControllers"`
	IngressControllers []string `yaml:"ingressControllers"`
	// CSI drivers of the PersistentVolumes it provides.
	CSIDrivers []string `yaml:"csiDrivers"`
	HelmCharts []string `yaml:"helmCharts"`
	// Add-ons of a distribution that install the same upstream, such as k3s's packaged Traefik.
	Addons    []Addon            `yaml:"addons"`
	Workloads []DetectedWorkload `yaml:"workloads"`
}

// Addon is an add-on of a distribution.
type Addon struct {
	// A reader ignores an entry of a distribution it does not know.
	Distribution string `yaml:"distribution"`
	Name         string `yaml:"name"`
}

// DetectedWorkload is a workload whose labels show the upstream.
type DetectedWorkload struct {
	Kind   string            `yaml:"kind"`
	Labels map[string]string `yaml:"labels"`
}

// Health is a read-only check of an installed component that applies nothing, so it can run
// on a production cluster.
type Health struct {
	Name string `yaml:"name"`
	// The objects to wait for.
	Resource HealthResource `yaml:"resource"`
	// The condition the objects reach, such as Available, for a kind that kstatus cannot judge.
	// Without it, the objects are ready when kstatus finds them Current.
	Condition string `yaml:"condition"`
	Timeout   string `yaml:"timeout"`
	// What to do when the check fails, in English. An installer shows it to the reader.
	Advice string `yaml:"advice"`
}

// HealthResource names the objects of one kind: one by name, or those that the selector selects.
type HealthResource struct {
	APIVersion string `yaml:"apiVersion"`
	Kind       string `yaml:"kind"`
	// The namespace of the objects, for a namespaced kind.
	Namespace string `yaml:"namespace"`
	// The name of one object.
	Name string `yaml:"name"`
	// The labels of the objects. An empty selector selects every object.
	Selector *LabelSelector `yaml:"selector"`
}

// LabelSelector is a Kubernetes label selector.
type LabelSelector struct {
	MatchLabels      map[string]string `yaml:"matchLabels"`
	MatchExpressions []struct {
		Key      string   `yaml:"key"`
		Operator string   `yaml:"operator"`
		Values   []string `yaml:"values"`
	} `yaml:"matchExpressions"`
}

// String returns s as kubectl -l reads it; empty for every object.
func (s LabelSelector) String() (string, error) {
	ls := &metav1.LabelSelector{MatchLabels: s.MatchLabels}
	for _, e := range s.MatchExpressions {
		ls.MatchExpressions = append(ls.MatchExpressions, metav1.LabelSelectorRequirement{
			Key: e.Key, Operator: metav1.LabelSelectorOperator(e.Operator), Values: e.Values})
	}
	selector, err := metav1.LabelSelectorAsSelector(ls)
	if err != nil {
		return "", err
	}
	return selector.String(), nil
}

// Wait returns the wait that runs h. A check with a condition waits for it, a Pod for its Ready
// condition, and any other object until kstatus finds it Current.
func (h Health) Wait() (Wait, error) {
	r := h.Resource
	group, version, ok := strings.Cut(r.APIVersion, "/")
	if !ok {
		group, version = "", r.APIVersion
	}
	// kubectl reads kind.version.group as a kind of that version and group.
	resource := strings.ToLower(r.Kind)
	if group != "" {
		resource += "." + version + "." + group
	}
	w := Wait{Resource: resource, Namespace: r.Namespace}
	if r.Name != "" {
		w.Resource += "/" + r.Name
	}
	if r.Selector != nil {
		selector, err := r.Selector.String()
		if err != nil {
			return Wait{}, err
		}
		w.LabelSelector, w.All = selector, selector == ""
	}
	switch {
	case h.Condition != "":
		w.Condition = "condition=" + h.Condition
	case group == "" && r.Kind == "Pod":
		w.Condition = "condition=Ready"
	}
	return w, nil
}

// Smoke is an e2e check after install.
type Smoke struct {
	Name string `yaml:"name"`
	// Objects to apply first, in namespace catalog-smoke.
	Manifest string `yaml:"manifest"`
	// What to wait for after the objects are applied.
	Wait    []Wait `yaml:"wait"`
	Timeout string `yaml:"timeout"`
}

// HelmName is the Helm release name.
func (r Release) HelmName() string { return cmp.Or(r.ReleaseName, r.Name) }

// Release returns the named release.
func (c *Component) Release(name string) (Release, bool) {
	i := slices.IndexFunc(c.Releases, func(r Release) bool { return r.Name == name })
	if i < 0 {
		return Release{}, false
	}
	return c.Releases[i], true
}

// Catalog is every component in the repository, sorted by ID.
type Catalog struct {
	Components []*Component
}

// Load reads components/<id>/component.yaml under root. It fails on any other file in
// components/, except the READMEs of a component, because the sourceDigest of a component covers
// its whole directory.
func Load(root string) (*Catalog, error) {
	dirs, err := os.ReadDir(filepath.Join(root, "components"))
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return nil, err
	}
	cat := &Catalog{}
	for _, d := range dirs {
		dir := path.Join("components", d.Name())
		if !d.IsDir() {
			return nil, fmt.Errorf("%s: a component is components/<id>/component.yaml", dir)
		}
		files, err := os.ReadDir(filepath.Join(root, dir))
		if err != nil {
			return nil, err
		}
		for _, f := range files {
			if f.Name() != "component.yaml" && f.Name() != "e2e.yaml" && !IsReadme(f.Name()) {
				return nil, fmt.Errorf("%s/%s: a component directory holds component.yaml, e2e.yaml and its READMEs only", dir, f.Name())
			}
		}
		rel := path.Join(dir, "component.yaml")
		data, err := os.ReadFile(filepath.Join(root, rel))
		if err != nil {
			return nil, err
		}
		c := &Component{Path: rel}
		if err := yaml.Unmarshal(data, c); err != nil {
			return nil, fmt.Errorf("%s: %w", rel, err)
		}
		c.ID = d.Name()
		if err := c.readE2E(root); err != nil {
			return nil, err
		}
		c.addDefaultAccounts()
		cat.Components = append(cat.Components, c)
	}
	slices.SortFunc(cat.Components, func(a, b *Component) int { return cmp.Compare(a.ID, b.ID) })
	return cat, nil
}

const defaultAccountPrefix = "default-account-"

// IsDefaultAccount reports whether the release is a namespace's default
// ServiceAccount, which every component of the namespace carries.
func (r Release) IsDefaultAccount() bool { return strings.HasPrefix(r.Name, defaultAccountPrefix) }

// addDefaultAccounts puts releases first that give each of the component's
// namespaces a default ServiceAccount mounting no token, so a Pod that names no
// account reaches nothing in the API. kube-system belongs to the distribution.
func (c *Component) addDefaultAccounts() {
	var added []Release
	seen := map[string]bool{"kube-system": true}
	for _, r := range c.Releases {
		if seen[r.Namespace] {
			continue
		}
		seen[r.Namespace] = true
		added = append(added, Release{
			Name:      defaultAccountPrefix + r.Namespace,
			Type:      "inline",
			Namespace: r.Namespace,
			Manifests: fmt.Sprintf("apiVersion: v1\nkind: ServiceAccount\nmetadata:\n  name: default\n  namespace: %s\nautomountServiceAccountToken: false\n", r.Namespace),
		})
	}
	c.Releases = append(added, c.Releases...)
}

// Get returns the component with the given ID.
func (cat *Catalog) Get(id string) (*Component, bool) {
	i := slices.IndexFunc(cat.Components, func(c *Component) bool { return c.ID == id })
	if i < 0 {
		return nil, false
	}
	return cat.Components[i], true
}

// provider resolves a reference: a component as is, a capability to the
// first component in id order that provides it. Components are sorted by id.
func (cat *Catalog) provider(ref Ref) (*Component, error) {
	if ref.Component != "" {
		if c, ok := cat.Get(ref.Component); ok {
			return c, nil
		}
		return nil, fmt.Errorf("unknown component %q", ref.Component)
	}
	for _, c := range cat.Components {
		if c.Capability() == ref.Capability {
			return c, nil
		}
	}
	return nil, fmt.Errorf("nothing provides %q", ref.Capability)
}

// InstallOrder returns what refs name and their dependencies, dependencies first.
func (cat *Catalog) InstallOrder(refs []Ref) ([]*Component, error) {
	var order []*Component
	state := map[*Component]int{} // 1 visiting, 2 done
	var visit func(c *Component) error
	visit = func(c *Component) error {
		switch state[c] {
		case 1:
			return fmt.Errorf("dependency cycle through %s", c.ID)
		case 2:
			return nil
		}
		state[c] = 1
		for _, ref := range c.Requires {
			dep, err := cat.provider(ref)
			if err != nil {
				return fmt.Errorf("%s: %w", c.ID, err)
			}
			if err := visit(dep); err != nil {
				return err
			}
		}
		state[c] = 2
		order = append(order, c)
		return nil
	}
	for _, ref := range refs {
		c, err := cat.provider(ref)
		if err != nil {
			return nil, err
		}
		if err := visit(c); err != nil {
			return nil, err
		}
	}
	return order, nil
}

// readE2E reads the component's test data, if it has any.
func (c *Component) readE2E(root string) error {
	rel := path.Join("components", c.ID, "e2e.yaml")
	data, err := os.ReadFile(filepath.Join(root, rel))
	if errors.Is(err, fs.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	dec := yaml.NewDecoder(bytes.NewReader(data))
	dec.KnownFields(true)
	if err := dec.Decode(&c.E2E); err != nil && !errors.Is(err, io.EOF) {
		return fmt.Errorf("%s: %w", rel, err)
	}
	return nil
}

// values returns a chart release's values. Comments are dropped.
func (c *Component) values(rel Release) (map[string]any, error) {
	vals := map[string]any{}
	if err := yaml.Unmarshal([]byte(rel.Values), &vals); err != nil {
		return nil, fmt.Errorf("%s/%s: %w", c.ID, rel.Name, err)
	}
	if vals == nil {
		vals = map[string]any{}
	}
	return vals, nil
}

// Generate is how the installer makes the value instead of asking. A reader does not fill in an
// input whose type it does not know.
type Generate struct {
	// random: bytes random bytes in encoding. clusterIP: a free address in the cluster's Service
	// CIDR, for a Service's fixed ClusterIP. A template generates random values only.
	Type string `yaml:"type"`
	// Random bytes to generate.
	Bytes int `yaml:"bytes"`
	// hex, or base64url without padding.
	Encoding string `yaml:"encoding"`
}

// Types of Generate.
const (
	GenerateRandom    = "random"
	GenerateClusterIP = "clusterIP"
)

// Random returns g.Bytes random bytes in g.Encoding, hex or base64url
// without padding.
func (g Generate) Random() string {
	b := make([]byte, g.Bytes)
	rand.Read(b)
	if g.Encoding == "hex" {
		return hex.EncodeToString(b)
	}
	return base64.RawURLEncoding.EncodeToString(b)
}
