// Reads Terraform AWS provider source (as data, never runs it) and prints, per resource, its top-level
// arguments and whether changing them forces a replacement. Output: JSON lines.
package main

import ("encoding/json"; "fmt"; "go/ast"; "go/parser"; "go/token"; "os"; "path/filepath"; "regexp"; "strings"; "strconv")

type Arg struct { Force, Computed, Settable, Cond bool }
type Res struct { Name, File string; Line int; Kind string; Args map[string]Arg; CustomizeDiff bool }

var re = regexp.MustCompile(`@(SDKResource|FrameworkResource)\("([a-z0-9_]+)"`)

func name(e ast.Expr) string { switch x := e.(type) { case *ast.Ident: return x.Name; case *ast.SelectorExpr: return name(x.X) + "." + x.Sel.Name }; return "" }
func key(e ast.Expr, consts map[string]string) string {
	if b, ok := e.(*ast.BasicLit); ok { s, _ := strconv.Unquote(b.Value); return s }
	n := name(e); n = n[strings.LastIndex(n, ".")+1:]; return consts[n]
}
func isTrue(e ast.Expr) bool { return name(e) == "true" }
func contains(n ast.Node, sub string) bool { f := false; ast.Inspect(n, func(x ast.Node) bool { if i, ok := x.(*ast.Ident); ok && strings.Contains(i.Name, sub) { f = true }; return !f }); return f }

func main() {
	root := os.Args[1]; fset := token.NewFileSet(); consts := map[string]string{}
	ast1, err := parser.ParseFile(fset, filepath.Join(root, "names/attr_consts_gen.go"), nil, 0)
	if err != nil { fmt.Fprintln(os.Stderr, "consts:", err) } else {
		ast.Inspect(ast1, func(n ast.Node) bool { if v, ok := n.(*ast.ValueSpec); ok { for i, id := range v.Names { if i < len(v.Values) { if b, ok := v.Values[i].(*ast.BasicLit); ok { s, _ := strconv.Unquote(b.Value); consts[id.Name] = s } } } }; return true }) }
	enc := json.NewEncoder(os.Stdout)
	filepath.Walk(filepath.Join(root, "internal/service"), func(p string, i os.FileInfo, err error) error {
		if err != nil || i.IsDir() || !strings.HasSuffix(p, ".go") || strings.HasSuffix(p, "_test.go") { return nil }
		f, err := parser.ParseFile(fset, p, nil, parser.ParseComments); if err != nil { return nil }
		for _, d := range f.Decls {
			fd, ok := d.(*ast.FuncDecl); if !ok || fd.Doc == nil { continue }
			m := re.FindStringSubmatch(fd.Doc.Text()); if m == nil { for _, c := range fd.Doc.List { if m = re.FindStringSubmatch(c.Text); m != nil { break } } }
			if m == nil { continue }
			rel, _ := filepath.Rel(root, p)
			r := Res{Name: m[2], File: rel, Line: fset.Position(fd.Pos()).Line, Kind: m[1], Args: map[string]Arg{}}
			var top *ast.CompositeLit
			scope := ast.Node(fd.Body)
			if m[1] == "FrameworkResource" { for _, d2 := range f.Decls { if g, ok := d2.(*ast.FuncDecl); ok && g.Name.Name == "Schema" && g.Recv != nil { scope = g.Body } } }
			ast.Inspect(scope, func(n ast.Node) bool {
				if top != nil { return false }
				if c, ok := n.(*ast.CompositeLit); ok { if mt, ok := c.Type.(*ast.MapType); ok { v := mt.Value; if s, ok := v.(*ast.StarExpr); ok { v = s.X }; vn := name(v); if vn == "schema.Schema" || vn == "schema.Attribute" { top = c; return false } } }
				return true })
			if top == nil { continue }
			r.CustomizeDiff = contains(fd.Body, "CustomizeDiff") || contains(fd.Body, "ForceNewIf")
			for _, e := range top.Elts { kv, ok := e.(*ast.KeyValueExpr); if !ok { continue }
				k := key(kv.Key, consts); if k == "" { continue }
				a := Arg{}
				if c, ok := kv.Value.(*ast.CompositeLit); ok { for _, e2 := range c.Elts { if k2, ok := e2.(*ast.KeyValueExpr); ok { switch name(k2.Key) {
					case "ForceNew": a.Force = isTrue(k2.Value)
					case "Computed": a.Computed = isTrue(k2.Value)
					case "Optional", "Required": a.Settable = a.Settable || isTrue(k2.Value)
					case "PlanModifiers": a.Force = contains(k2.Value, "RequiresReplace"); a.Cond = contains(k2.Value, "RequiresReplaceIf") } } } } else { a.Settable = true; a.Cond = true }
				r.Args[k] = a }
			enc.Encode(r)
		}
		return nil })
}
