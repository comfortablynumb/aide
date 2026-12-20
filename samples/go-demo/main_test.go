package main

import "testing"

func TestInitials(t *testing.T) {
	if got := Initials("native ide"); got != "NI" {
		t.Fatalf("Initials = %q, want NI", got)
	}
}
