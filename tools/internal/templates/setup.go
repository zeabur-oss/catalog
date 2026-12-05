package templates

import (
	"encoding/json"
	"fmt"
	"strings"

	"k8s.io/apimachinery/pkg/apis/meta/v1/unstructured"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
	"github.com/zeabur-oss/catalog/tools/internal/kubeobj"
)

// SplitSetup splits manifest, a render of r, into the objects to apply first and the objects of
// r.Setup.Gates, which wait until the setup Job is complete. Each is a List, or nil when it has no
// objects.
func SplitSetup(r *Template, manifest []byte) (first, gated []byte, err error) {
	objs, err := kubeobj.Decode(manifest)
	if err != nil {
		return nil, nil, err
	}
	var now, later []*unstructured.Unstructured
	for _, o := range objs {
		if r.Setup != nil && r.Setup.gates(o) {
			later = append(later, o)
		} else {
			now = append(now, o)
		}
	}
	if first, err = list(now); err != nil {
		return nil, nil, err
	}
	gated, err = list(later)
	return first, gated, err
}

func (s *Setup) gates(o *unstructured.Unstructured) bool {
	for _, g := range s.Gates {
		if g.APIVersion == o.GetAPIVersion() && g.Kind == o.GetKind() && g.Name == o.GetName() {
			return true
		}
	}
	return false
}

func list(items []*unstructured.Unstructured) ([]byte, error) {
	if len(items) == 0 {
		return nil, nil
	}
	return json.Marshal(map[string]any{"apiVersion": "v1", "kind": "List", "items": items})
}

// applySetupGates waits until the setup Job of r in ns is complete, checks that no gated object
// exists before then, and applies gated.
func applySetupGates(r *Template, ns string, gated []byte) error {
	if _, err := catalog.Kubectl(nil, "wait", "-n", ns, "job/"+r.Setup.Job, "--for=condition=Complete", "--timeout=15m"); err != nil {
		return fmt.Errorf("setup job %s: %w", r.Setup.Job, err)
	}
	for _, g := range r.Setup.Gates {
		out, err := catalog.Kubectl(nil, "get", "-n", ns, g.Resource(), g.Name, "--ignore-not-found", "-o", "name")
		if err != nil {
			return err
		}
		if strings.TrimSpace(out) != "" {
			return fmt.Errorf("%s %s exists before the setup job %s completed", g.Kind, g.Name, r.Setup.Job)
		}
	}
	if gated == nil {
		return nil
	}
	_, err := catalog.Kubectl(gated, "apply", "-n", ns, "-f", "-")
	return err
}
