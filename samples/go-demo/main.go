	// A tiny program for trying AIDE with Go.
package main

import (
	"fmt"
	"strings"
)

// Initials returns the upper-cased first letter of every word.
func Initials(name string) string {
	var out strings.Builder

	for _, word := range strings.Fields(name) {
		out.WriteString(strings.ToUpper(word[:1]))
	}

	return out.String()
}

func main() {
	fmt.Println(Initials("advanced integrated development environment"))
}
