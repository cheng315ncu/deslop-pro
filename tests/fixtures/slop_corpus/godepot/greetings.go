package godepot

import (
	"fmt"
	"strings"

	"example.com/slop-corpus/godepot/common"
	"example.com/slop-corpus/godepot/geometry"
)

type RequestContext struct {
	Locale string
	UserID int
}

type Greeter struct{}

// expect: tramp-data param=context
func (g Greeter) Greet(context RequestContext, name string) string {
	trimmed := strings.TrimSpace(name)
	return g.compose(context, trimmed)
}

func (g Greeter) compose(context RequestContext, name string) string {
	title := "Dear " + common.Initials(name)
	return g.localize(context, title)
}

func (g Greeter) localize(context RequestContext, text string) string {
	collapsed := strings.ReplaceAll(text, "  ", " ")
	return g.render(context, collapsed)
}

func (g Greeter) render(context RequestContext, text string) string {
	return fmt.Sprintf("[%s#%d] %s", context.Locale, context.UserID, text)
}

// clean: tramp-data
func (g Greeter) Farewell(context RequestContext, name string) string {
	return g.signOff(context, strings.TrimSpace(name))
}

func (g Greeter) signOff(context RequestContext, name string) string {
	if context.Locale == "" {
		return "Bye " + name
	}
	return g.render(context, name)
}

// clean: tramp-data
func ShortGreeting(context RequestContext, name string) string {
	shouted := strings.ToUpper(name)
	return Greeter{}.localize(context, shouted)
}

func SeatQuadrant(x, y int) int {
	return geometry.Quadrant(geometry.At(x, y))
}
