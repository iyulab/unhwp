using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;

namespace Unhwp;

/// <summary>
/// Exception thrown when an unhwp operation fails.
/// </summary>
public class UnhwpException : Exception
{
    /// <summary>
    /// Why the call failed — lets a caller branch on the reason (report a damaged file
    /// on <see cref="UnhwpErrorKind.OleContainer"/>, an unsupported input on
    /// <see cref="UnhwpErrorKind.UnsupportedFormat"/>) without matching on
    /// <see cref="Exception.Message"/>.
    /// </summary>
    /// <remarks>
    /// <see cref="UnhwpErrorKind.Other"/> when the failure did not come from the native
    /// library and so carries no classification. Never
    /// <see cref="UnhwpErrorKind.None"/>, which means success — a thrown exception is
    /// not a success.
    /// </remarks>
    public UnhwpErrorKind Kind { get; }

    /// <summary>
    /// Initialize an unhwp exception with a native or wrapper error message.
    /// </summary>
    /// <param name="message">The error message.</param>
    public UnhwpException(string message) : this(message, UnhwpErrorKind.Other) { }

    /// <summary>
    /// Initialize an unhwp exception with a message and the reason the call failed.
    /// </summary>
    /// <param name="message">The error message.</param>
    /// <param name="kind">Why the call failed.</param>
    public UnhwpException(string message, UnhwpErrorKind kind) : base(message)
    {
        Kind = kind;
    }

    /// <summary>
    /// Initialize an unhwp exception with a message and an inner exception.
    /// </summary>
    /// <param name="message">The error message.</param>
    /// <param name="innerException">The underlying exception.</param>
    public UnhwpException(string message, Exception innerException) : base(message, innerException)
    {
        Kind = UnhwpErrorKind.Other;
    }
}

/// <summary>
/// Represents a parsed HWP/HWPX document.
/// </summary>
/// <remarks>
/// This class provides methods to extract content from HWP and HWPX
/// documents in various formats (Markdown, plain text, JSON).
/// </remarks>
public class UnhwpDocument : IDisposable
{
    private IntPtr _handle;
    private bool _disposed;

    private UnhwpDocument(IntPtr handle)
    {
        _handle = handle;
    }

    /// <summary>
    /// Get the unhwp library version.
    /// </summary>
    public static string Version
    {
        get
        {
            var ptr = NativeMethods.unhwp_version();
            return ptr == IntPtr.Zero ? "unknown" : PtrToStringUtf8(ptr);
        }
    }

    /// <summary>
    /// Parse a document from a file path.
    /// </summary>
    /// <param name="path">Path to the document file</param>
    /// <param name="options">Parsing options; the library's defaults when omitted.</param>
    /// <returns>Parsed document</returns>
    /// <exception cref="UnhwpException">If parsing fails</exception>
    /// <exception cref="FileNotFoundException">If file doesn't exist</exception>
    public static UnhwpDocument ParseFile(string path, ParseOptions? options = null)
    {
        if (!System.IO.File.Exists(path))
            throw new System.IO.FileNotFoundException($"File not found: {path}", path);

        var handle = NativeMethods.unhwp_parse_file_with_options(path, options?.ToJson());
        if (handle == IntPtr.Zero)
            throw NativeFailure($"Failed to parse {path}");

        return new UnhwpDocument(handle);
    }

    /// <summary>
    /// Parse a document from a byte array.
    /// </summary>
    /// <param name="data">Document content as bytes</param>
    /// <param name="options">Parsing options; the library's defaults when omitted.</param>
    /// <returns>Parsed document</returns>
    /// <exception cref="UnhwpException">If parsing fails</exception>
    public static UnhwpDocument ParseBytes(byte[] data, ParseOptions? options = null)
    {
        var optionsJson = options?.ToJson();
        var dataPtr = Marshal.AllocHGlobal(data.Length);
        try
        {
            Marshal.Copy(data, 0, dataPtr, data.Length);
            var handle = NativeMethods.unhwp_parse_bytes_with_options(dataPtr, (UIntPtr)data.Length, optionsJson);
            if (handle == IntPtr.Zero)
                throw NativeFailure("Failed to parse bytes");

            return new UnhwpDocument(handle);
        }
        finally
        {
            Marshal.FreeHGlobal(dataPtr);
        }
    }

    /// <summary>
    /// Convert the document to Markdown.
    /// </summary>
    /// <param name="options">Rendering options; the library's defaults when omitted.</param>
    /// <returns>Markdown string</returns>
    /// <exception cref="UnhwpException">
    /// If rendering fails — with <see cref="UnhwpErrorKind.InvalidArgument"/> when an option
    /// cannot be honoured, such as a <see cref="MarkdownOptions.MaxHeadingLevel"/> outside 1-6.
    /// </exception>
    public string ToMarkdown(MarkdownOptions? options = null)
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_to_markdown_with_options(_handle, options?.ToJson());
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to convert to markdown");

        try
        {
            return PtrToStringUtf8(ptr);
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Convert the document to plain text.
    /// </summary>
    /// <returns>Plain text string</returns>
    public string ToText()
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_to_text(_handle);
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to convert to text");

        try
        {
            return PtrToStringUtf8(ptr);
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Convert the document to JSON.
    /// </summary>
    /// <param name="compact">Use compact JSON format</param>
    /// <returns>JSON string</returns>
    public string ToJson(bool compact = false)
    {
        ThrowIfDisposed();
        int format = compact ? NativeMethods.UNHWP_JSON_COMPACT : NativeMethods.UNHWP_JSON_PRETTY;
        var ptr = NativeMethods.unhwp_to_json(_handle, format);
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to convert to JSON");

        try
        {
            return PtrToStringUtf8(ptr);
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Get plain text content (faster than ToText for simple extraction).
    /// </summary>
    /// <returns>Plain text string</returns>
    public string PlainText()
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_plain_text(_handle);
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to get plain text");

        try
        {
            return PtrToStringUtf8(ptr);
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Whether the document is an HWP distribution document (배포용 문서). Its body is
    /// encrypted; the text and Markdown hold only the notice that it needs a newer viewer.
    /// </summary>
    public bool IsDistribution
    {
        get
        {
            ThrowIfDisposed();
            var flag = NativeMethods.unhwp_is_distribution(_handle);
            if (flag < 0)
                throw NativeFailure("Failed to get distribution flag");
            return flag == 1;
        }
    }

    /// <summary>
    /// Get the number of sections in the document.
    /// </summary>
    public int SectionCount
    {
        get
        {
            ThrowIfDisposed();
            var count = NativeMethods.unhwp_section_count(_handle);
            if (count < 0)
                throw NativeFailure("Failed to get section count");
            return count;
        }
    }

    /// <summary>
    /// Get the number of resources in the document.
    /// </summary>
    public int ResourceCount
    {
        get
        {
            ThrowIfDisposed();
            var count = NativeMethods.unhwp_resource_count(_handle);
            if (count < 0)
                throw NativeFailure("Failed to get resource count");
            return count;
        }
    }

    /// <summary>
    /// Get the document title, if set.
    /// </summary>
    public string? Title
    {
        get
        {
            ThrowIfDisposed();
            var ptr = NativeMethods.unhwp_get_title(_handle);
            if (ptr == IntPtr.Zero)
                return null;

            try
            {
                return PtrToStringUtf8(ptr);
            }
            finally
            {
                NativeMethods.unhwp_free_string(ptr);
            }
        }
    }

    /// <summary>
    /// Get the document author, if set.
    /// </summary>
    public string? Author
    {
        get
        {
            ThrowIfDisposed();
            var ptr = NativeMethods.unhwp_get_author(_handle);
            if (ptr == IntPtr.Zero)
                return null;

            try
            {
                return PtrToStringUtf8(ptr);
            }
            finally
            {
                NativeMethods.unhwp_free_string(ptr);
            }
        }
    }

    /// <summary>
    /// Get every table of the document as delimited text, in reading order.
    /// </summary>
    /// <remarks>
    /// Each table is CSV (RFC 4180), or tab-separated when <paramref name="tsv"/> is true: a
    /// merged cell's text is in its top-left position and the positions it covers are empty,
    /// so every record has the same number of fields; records end with CRLF.
    /// </remarks>
    /// <param name="tsv">Tab-separated instead of comma-separated.</param>
    /// <returns>The tables with their section and place in it; empty when there are none.</returns>
    /// <exception cref="UnhwpException">If the tables cannot be produced.</exception>
    public IReadOnlyList<TableText> GetTables(bool tsv = false)
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_tables(_handle, tsv ? 1 : 0);
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to get tables");

        try
        {
            var json = PtrToStringUtf8(ptr);
            return JsonSerializer.Deserialize(json, UnhwpJsonContext.Default.TableTextArray)
                ?? throw new UnhwpException("Failed to deserialize tables");
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// What the output leaves out: sections that could not be read, and the protected body of a
    /// distribution document.
    /// </summary>
    /// <returns>
    /// One entry to each reason and unit; none when nothing is known to be missing. The output is
    /// incomplete when an entry's <see cref="Omission.Lost"/> is set.
    /// </returns>
    public Omission[] GetOmissions()
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_omissions(_handle);
        if (ptr == IntPtr.Zero)
            throw NativeFailure("Failed to get omissions");

        try
        {
            return JsonSerializer.Deserialize(PtrToStringUtf8(ptr), UnhwpJsonContext.Default.OmissionArray)
                ?? throw new UnhwpException("Failed to deserialize omissions");
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Get list of resource IDs in the document.
    /// </summary>
    /// <returns>Array of resource ID strings</returns>
    public string[] GetResourceIds()
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_get_resource_ids(_handle);
        if (ptr == IntPtr.Zero)
            return Array.Empty<string>();

        try
        {
            var json = PtrToStringUtf8(ptr);
            return JsonSerializer.Deserialize(json, UnhwpJsonContext.Default.StringArray) ?? Array.Empty<string>();
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Get metadata for a resource.
    /// </summary>
    /// <param name="resourceId">The resource ID</param>
    /// <returns>Resource metadata as JSON, or null if not found</returns>
    public JsonDocument? GetResourceInfo(string resourceId)
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_get_resource_info(_handle, resourceId);
        if (ptr == IntPtr.Zero)
            return null;

        try
        {
            var json = PtrToStringUtf8(ptr);
            return JsonDocument.Parse(json);
        }
        finally
        {
            NativeMethods.unhwp_free_string(ptr);
        }
    }

    /// <summary>
    /// Get binary data for a resource.
    /// </summary>
    /// <param name="resourceId">The resource ID</param>
    /// <returns>Resource data as bytes, or null if not found</returns>
    public byte[]? GetResourceData(string resourceId)
    {
        ThrowIfDisposed();
        var ptr = NativeMethods.unhwp_get_resource_data(_handle, resourceId, out var length);
        if (ptr == IntPtr.Zero)
            return null;

        try
        {
            var data = new byte[(int)length];
            Marshal.Copy(ptr, data, 0, data.Length);
            return data;
        }
        finally
        {
            NativeMethods.unhwp_free_bytes(ptr, length);
        }
    }

    private static string GetLastError()
    {
        var ptr = NativeMethods.unhwp_last_error();
        if (ptr == IntPtr.Zero)
            return "Unknown error";
        return PtrToStringUtf8(ptr);
    }

    /// <summary>
    /// Read the native classification of the last failure.
    /// </summary>
    /// <remarks>
    /// An unrecognised number is passed through unchanged rather than folded into
    /// <see cref="UnhwpErrorKind.Other"/>, so a newer native library stays usable and
    /// the raw value survives in logs. Zero is the one value that cannot stand: we are
    /// building a failure, and zero means success.
    /// </remarks>
    private static UnhwpErrorKind GetLastErrorKind()
    {
        var kind = NativeMethods.unhwp_last_error_kind();
        return kind == (int)UnhwpErrorKind.None ? UnhwpErrorKind.Other : (UnhwpErrorKind)kind;
    }

    /// <summary>
    /// Build the exception for a failed native call, carrying both its message and its
    /// classification.
    /// </summary>
    /// <remarks>
    /// Every native failure goes through here so that no throw site can quietly drop
    /// the classification and leave the caller with <see cref="UnhwpErrorKind.Other"/>.
    /// </remarks>
    private static UnhwpException NativeFailure(string operation) =>
        new UnhwpException($"{operation}: {GetLastError()}", GetLastErrorKind());

    private static string PtrToStringUtf8(IntPtr ptr)
    {
        if (ptr == IntPtr.Zero)
            return string.Empty;

        // Find null terminator
        int len = 0;
        while (Marshal.ReadByte(ptr, len) != 0)
            len++;

        if (len == 0)
            return string.Empty;

        byte[] buffer = new byte[len];
        Marshal.Copy(ptr, buffer, 0, len);
        return Encoding.UTF8.GetString(buffer);
    }

    private void ThrowIfDisposed()
    {
        if (_disposed)
            throw new ObjectDisposedException(nameof(UnhwpDocument));
    }

    /// <summary>
    /// Releases all resources used by this <see cref="UnhwpDocument"/> instance.
    /// </summary>
    public void Dispose()
    {
        Dispose(true);
        GC.SuppressFinalize(this);
    }

    /// <summary>
    /// Releases the unmanaged resources used by this <see cref="UnhwpDocument"/>
    /// and optionally releases the managed resources.
    /// </summary>
    /// <param name="disposing">
    /// <see langword="true"/> to release both managed and unmanaged resources;
    /// <see langword="false"/> to release only unmanaged resources.
    /// </param>
    protected virtual void Dispose(bool disposing)
    {
        if (!_disposed)
        {
            if (_handle != IntPtr.Zero)
            {
                NativeMethods.unhwp_free_document(_handle);
                _handle = IntPtr.Zero;
            }
            _disposed = true;
        }
    }

    /// <summary>
    /// Finalizer that ensures the native document handle is freed
    /// if <see cref="Dispose()"/> was not called explicitly.
    /// </summary>
    ~UnhwpDocument()
    {
        Dispose(false);
    }
}
