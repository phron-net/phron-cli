package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
)

const (
	defaultEndpoint = "https://api.phron.net"
	defaultTokenURL = "https://auth.atestum.com/oauth/v2/token"
)

// config is what the helper reads from the environment, as the Terraform
// provider does.
type config struct {
	clientID     string
	clientSecret string
	scope        string
	endpoint     string
	tokenURL     string
}

// scopeFor is the OAuth scope the API requires for a Phron project: the OpenID
// scope, the project audience and the resource-owner claim.
func scopeFor(projectID string) string {
	return "openid urn:zitadel:iam:org:project:id:" + projectID + ":aud urn:zitadel:iam:user:resourceowner"
}

func envOr(name, fallback string) string {
	if v := strings.TrimSpace(os.Getenv(name)); v != "" {
		return v
	}
	return fallback
}

// configFromEnv reads and checks the configuration.
func configFromEnv() (config, error) {
	c := config{
		clientID:     envOr("PHRON_CLIENT_ID", ""),
		clientSecret: envOr("PHRON_CLIENT_SECRET", ""),
		scope:        envOr("PHRON_SCOPE", ""),
		endpoint:     strings.TrimRight(envOr("PHRON_ENDPOINT", defaultEndpoint), "/"),
		tokenURL:     envOr("PHRON_TOKEN_URL", defaultTokenURL),
	}
	if c.clientID == "" {
		return c, errors.New("set PHRON_CLIENT_ID to the API client's client ID")
	}
	if c.clientSecret == "" {
		return c, errors.New("set PHRON_CLIENT_SECRET to the API client's client secret")
	}
	if c.scope == "" {
		project := envOr("PHRON_PROJECT_ID", "")
		if project == "" {
			return c, errors.New("set PHRON_PROJECT_ID (or PHRON_SCOPE), as shown on the console's API clients page")
		}
		c.scope = scopeFor(project)
	}
	return c, nil
}

// fetchToken exchanges the client credentials for an access token.
func fetchToken(ctx context.Context, c config) (string, error) {
	form := url.Values{
		"grant_type": {"client_credentials"},
		"scope":      {c.scope},
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.tokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.SetBasicAuth(url.QueryEscape(c.clientID), url.QueryEscape(c.clientSecret))
	client := &http.Client{Timeout: 30 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("the token request failed: %w", err)
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<16))
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("the sign-in was refused (%s); check the client ID, secret and project id", resp.Status)
	}
	var out struct {
		AccessToken string `json:"access_token"`
	}
	if err := json.Unmarshal(body, &out); err != nil || out.AccessToken == "" {
		return "", errors.New("the token response held no access token")
	}
	return out.AccessToken, nil
}
