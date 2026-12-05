package catalog

import (
	"crypto/x509"
	"encoding/pem"
	"reflect"
	"testing"
)

func TestE2ETestDataTakesTheStore(t *testing.T) {
	e := ComponentE2E{
		Values: map[string]map[string]any{"velero": {"locations": []any{
			map[string]any{"s3Url": "{{.S3.Endpoint}}", "default": true},
		}}},
		Secrets: map[string]map[string]string{"creds": {"cloud": "id={{.S3.AccessKey}}"}},
	}
	r := newRun()
	r.s3 = &S3{Endpoint: "https://s3.test", AccessKey: "ak"}
	got, err := expandE2E(e, inputData{r})
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]any{"locations": []any{map[string]any{"s3Url": "https://s3.test", "default": true}}}
	if !reflect.DeepEqual(got.Values["velero"], want) || got.Secrets["creds"]["cloud"] != "id=ak" {
		t.Errorf("test data = %v", got)
	}
	if _, err := expandE2E(ComponentE2E{Secrets: map[string]map[string]string{"s": {"k": "{{.ID}}"}}}, inputData{r}); err == nil {
		t.Error("a field of no store expanded")
	}
}

func TestTheStoreCertificateVerifiesWithTheTestCA(t *testing.T) {
	host := "s3.catalog-e2e-s3.svc"
	ca, cert, _, err := testCertificates(host)
	if err != nil {
		t.Fatal(err)
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(ca) {
		t.Fatal("the CA is not PEM")
	}
	block, _ := pem.Decode(cert)
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{host, host + ".cluster.local"} {
		if _, err := leaf.Verify(x509.VerifyOptions{DNSName: name, Roots: roots}); err != nil {
			t.Errorf("%s: %v", name, err)
		}
	}
	if _, err := leaf.Verify(x509.VerifyOptions{DNSName: host}); err == nil {
		t.Error("the certificate verifies without the test CA")
	}
}
