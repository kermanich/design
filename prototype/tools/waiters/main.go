// Answer key for the extraction test: every waiter, retry and forced replacement in the given provider files, by syntax tree.
package main

import ("bytes"; "encoding/json"; "go/ast"; "go/parser"; "go/printer"; "go/token"; "os"; "strings")

func main() {
	enc := json.NewEncoder(os.Stdout); enc.SetEscapeHTML(false)
	for _, p := range os.Args[1:] {
		fs := token.NewFileSet(); f, err := parser.ParseFile(fs, p, nil, 0); if err != nil { panic(err) }
		src := func(n ast.Node) string { var b bytes.Buffer; printer.Fprint(&b, fs, n); return strings.Join(strings.Fields(b.String()), " ") }
		for _, d := range f.Decls { fn := ""; if fd, ok := d.(*ast.FuncDecl); ok { fn = fd.Name.Name }
			ast.Inspect(d, func(n ast.Node) bool {
				switch x := n.(type) {
				case *ast.CompositeLit:
					if x.Type != nil && strings.HasSuffix(src(x.Type), "StateChangeConf") { m := map[string]any{"kind": "waiter", "file": p, "func": fn, "line": fs.Position(x.Pos()).Line}
						for _, e := range x.Elts { kv := e.(*ast.KeyValueExpr); m[strings.ToLower(src(kv.Key))] = src(kv.Value) }; enc.Encode(m) }
				case *ast.CallExpr:
					s := src(x.Fun); if i := strings.Index(s, "["); i > 0 { s = s[:i] }
					if strings.HasPrefix(s, "tfresource.Retry") { a := []string{}; for _, e := range x.Args { if _, ok := e.(*ast.FuncLit); !ok { a = append(a, src(e)) } else { a = append(a, "func") } }
						enc.Encode(map[string]any{"kind": "retry", "file": p, "func": fn, "line": fs.Position(x.Pos()).Line, "call": s, "args": a}) }
				case *ast.KeyValueExpr:
					if c, ok := x.Value.(*ast.CompositeLit); ok { for _, e := range c.Elts { if k, ok := e.(*ast.KeyValueExpr); ok && src(k.Key) == "ForceNew" && src(k.Value) == "true" { enc.Encode(map[string]any{"kind": "force_new", "file": p, "attr": src(x.Key), "line": fs.Position(k.Pos()).Line}) } } }
				}
				return true }) } }
}
