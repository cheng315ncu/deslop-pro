package goslop

// expect: speculative-abstraction
type priceSource interface {
	quote(units int) int
}

type fixedPrice struct{}

var _ priceSource = fixedPrice{}

func (fixedPrice) quote(units int) int {
	return units * 4
}

func calculatePrice(source priceSource, units int) int {
	return source.quote(units)
}

func currentPrice(units int) int {
	return calculatePrice(fixedPrice{}, units)
}

// expect: speculative-abstraction
type catalogRefresh interface {
	refreshCatalog()
}

// clean: speculative-abstraction
type messageSink interface {
	pushMessage(string)
}

type noticeBoard struct {
	messages []string
}

var _ messageSink = (*noticeBoard)(nil)

func (board *noticeBoard) pushMessage(message string) {
	board.messages = append(board.messages, message)
}

func announce(sink messageSink) {
	sink.pushMessage("ready")
}
