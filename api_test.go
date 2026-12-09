package main

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"connectrpc.com/connect"

	phronv1 "github.com/phron-net/api/gen/zonhoren/phron/v1"
)

// TestServerClientSendsConnectJSON: the door denies a protobuf call to a
// Workspace-scoped procedure, so the client must send application/json.
func TestServerClientSendsConnectJSON(t *testing.T) {
	var contentType string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		contentType = r.Header.Get("Content-Type")
		w.Header().Set("Content-Type", "application/json")
		w.Write([]byte(`{"servers":[]}`))
	}))
	defer srv.Close()

	client := newServerClient(srv.URL, "tok")
	if _, err := client.ListServers(context.Background(), connect.NewRequest(&phronv1.ListServersRequest{})); err != nil {
		t.Fatalf("ListServers: %v", err)
	}
	if !strings.HasPrefix(contentType, "application/json") {
		t.Fatalf("request Content-Type = %q, want application/json", contentType)
	}
}
