import Foundation

public enum ActionsInsightsPeriod: String, CaseIterable, Codable, Identifiable, Sendable {
    case previousMonth
    case last7Days
    case last30Days
    case last90Days

    public var id: String { rawValue }

    public func dateInterval(
        containing now: Date,
        calendar: Calendar
    ) -> DateInterval {
        switch self {
        case .previousMonth:
            let components = calendar.dateComponents([.year, .month], from: now)
            guard
                let startOfCurrentMonth = calendar.date(from: components),
                let startOfPreviousMonth = calendar.date(byAdding: .month, value: -1, to: startOfCurrentMonth)
            else {
                return rollingDateInterval(dayCount: 30, endingAt: now, calendar: calendar)
            }

            return DateInterval(start: startOfPreviousMonth, end: startOfCurrentMonth)
        case .last7Days:
            return rollingDateInterval(dayCount: 7, endingAt: now, calendar: calendar)
        case .last30Days:
            return rollingDateInterval(dayCount: 30, endingAt: now, calendar: calendar)
        case .last90Days:
            return rollingDateInterval(dayCount: 90, endingAt: now, calendar: calendar)
        }
    }

    private func rollingDateInterval(
        dayCount: Int,
        endingAt now: Date,
        calendar: Calendar
    ) -> DateInterval {
        let start = calendar.date(byAdding: .day, value: -dayCount, to: now) ?? now
        return DateInterval(start: start, end: now)
    }
}
