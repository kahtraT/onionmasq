package main

import "C"

//export SanityCheck
func SanityCheck() C.int {
	return 42;
}

func main() {}
