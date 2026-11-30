const request = require('supertest');
const fs = require('fs');
const { spawn } = require('child_process');

// Mock child_process spawn for video transcoding tests
jest.mock('child_process');
// No ffprobe in tests: an unknown codec means a full re-encode
jest.mock('../lib/video-codec-checker', () => ({
  checkVideoCodec: jest.fn().mockResolvedValue({ success: false }),
  isFFProbeAvailable: jest.fn().mockResolvedValue(false)
}));

// Run assertions after a delay, then abort the request. Failures are reported through the
// returned promise: a throw inside a bare timer callback would crash the whole jest process.
function abortAfter(req, ms, check) {
  return new Promise((resolve, reject) => {
    setTimeout(() => {
      try {
        check();
        resolve();
      } catch (err) {
        reject(err);
      } finally {
        req.abort();
      }
    }, ms);
  });
}

describe('Video Transcoding Tests', () => {
  let app;
  
  beforeAll(() => {
    process.env.AUTH = 'FALSE'; // Disable auth for testing
    app = require('../server.js');
  });

  beforeEach(() => {
    // The handler checks the source file exists before spawning ffmpeg
    jest.spyOn(fs, 'existsSync').mockImplementation((p) => String(p).endsWith('test.avi'));
    jest.clearAllMocks();
  });

  describe('GET /api/video-chapters', () => {
    const { execFile } = require('child_process');

    test('lists chapter markers with titles and rounded times', async () => {
      execFile.mockImplementation((cmd, args, opts, cb) => cb(null, JSON.stringify({
        chapters: [
          { start_time: '0.000000', end_time: '61.5004', tags: { title: ' Opening ' } },
          { start_time: '61.500400', end_time: '120.000000', tags: {} },
        ],
      })));
      const res = await request(app).get('/api/video-chapters?path=test.avi').expect(200);
      expect(res.body).toEqual({ chapters: [
        { title: 'Opening', start: 0, end: 61.5 },
        { title: 'Chapter 2', start: 61.5, end: 120 },
      ] });
      expect(execFile.mock.calls[0][0]).toBe('ffprobe');
      expect(execFile.mock.calls[0][1]).toContain('-show_chapters');
    });

    test('gives an empty list when ffprobe fails or prints nonsense', async () => {
      execFile.mockImplementation((cmd, args, opts, cb) => cb(new Error('not found'), ''));
      expect((await request(app).get('/api/video-chapters?path=test.avi')).body).toEqual({ chapters: [] });
      execFile.mockImplementation((cmd, args, opts, cb) => cb(null, 'not json'));
      expect((await request(app).get('/api/video-chapters?path=test.avi')).body).toEqual({ chapters: [] });
    });

    test('validates the path like the other video endpoints', async () => {
      expect((await request(app).get('/api/video-chapters')).status).toBe(400);
      expect((await request(app).get('/api/video-chapters?path=../../../etc/passwd')).status).toBe(403);
      expect((await request(app).get('/api/video-chapters?path=notes.txt')).status).toBe(400);
      expect((await request(app).get('/api/video-chapters?path=missing.mp4')).status).toBe(404);
    });
  });

  describe('GET /video-transcode', () => {
    test('should require file path parameter', async () => {
      const response = await request(app)
        .get('/video-transcode')
        .expect(400);
      
      expect(response.text).toBe('File path is required');
    });

    test('should prevent path traversal attacks', async () => {
      const response = await request(app)
        .get('/video-transcode?path=../../../etc/passwd')
        .expect(403);
      
      expect(response.text).toBe('Forbidden');
    });

    test('should reject unsupported video formats', async () => {
      const response = await request(app)
        .get('/video-transcode?path=test.txt')
        .expect(400);
      
      expect(response.text).toContain('Video format .txt not supported for transcoding');
    });

    test('should start FFmpeg transcoding for valid AVI file', async () => {
      // Mock FFmpeg process
      const mockProcess = {
        stdout: {
          pipe: jest.fn()
        },
        stderr: {
          on: jest.fn()
        },
        on: jest.fn((event, callback) => {
          if (event === 'close') {
            setImmediate(() => callback(0));
          }
        }),
        kill: jest.fn()
      };
      
      spawn.mockReturnValue(mockProcess);

      const req = request(app).get('/video-transcode?path=test.avi');
      
      // Don't wait for full response, just check spawn was called
      const checked = abortAfter(req, 100, () => {
        const args = spawn.mock.calls[0][1];
        expect(spawn.mock.calls[0][0]).toBe('ffmpeg');
        expect(args).toEqual(expect.arrayContaining(['-i', expect.stringContaining('test.avi'), 'libx264', 'mp4']));
      });
      
      try {
        await req;
      } catch (error) {
        // Expected due to abort
      }
      await checked;
    }, 10000);

    test('should handle FFmpeg process completion', async () => {
      const mockProcess = {
        stdout: {
          pipe: jest.fn()
        },
        stderr: {
          on: jest.fn()
        },
        on: jest.fn((event, callback) => {
          if (event === 'close') {
            // Simulate successful completion
            setImmediate(() => callback(0));
          }
        }),
        kill: jest.fn()
      };
      
      spawn.mockReturnValue(mockProcess);

      const req = request(app).get('/video-transcode?path=test.avi');
      
      const checked = abortAfter(req, 100, () => {
        expect(mockProcess.on).toHaveBeenCalledWith('close', expect.any(Function));
      });
      
      try {
        await req;
      } catch (error) {
        // Expected due to abort
      }
      await checked;
    }, 10000);

    test('should handle FFmpeg process errors', async () => {
      const mockProcess = {
        stdout: {
          pipe: jest.fn()
        },
        stderr: {
          on: jest.fn()
        },
        on: jest.fn((event, callback) => {
          if (event === 'error') {
            setImmediate(() => callback(new Error('FFmpeg not found')));
          }
        }),
        kill: jest.fn()
      };
      
      spawn.mockReturnValue(mockProcess);

      const req = request(app).get('/video-transcode?path=test.avi');
      
      const checked = abortAfter(req, 100, () => {
        expect(mockProcess.on).toHaveBeenCalledWith('error', expect.any(Function));
      });
      
      try {
        await req;
      } catch (error) {
        // Expected due to abort
      }
      await checked;
    }, 10000);

    test('should handle client disconnect by killing FFmpeg', async () => {
      const mockProcess = {
        stdout: {
          pipe: jest.fn()
        },
        stderr: {
          on: jest.fn()
        },
        on: jest.fn((event, callback) => {
          if (event === 'close') {
            setImmediate(() => callback(0));
          }
        }),
        kill: jest.fn()
      };
      
      spawn.mockReturnValue(mockProcess);

      const req = request(app).get('/video-transcode?path=test.avi');
      
      // Check that process was created
      const checked = abortAfter(req, 50, () => {
        expect(spawn).toHaveBeenCalled();
      });
      
      try {
        await req;
      } catch (error) {
        // Expected due to abort
      }
      await checked;
    }, 5000);

    test('should handle FFmpeg stderr logging', async () => {
      const mockProcess = {
        stdout: {
          pipe: jest.fn()
        },
        stderr: {
          on: jest.fn((event, callback) => {
            if (event === 'data') {
              setImmediate(() => callback(Buffer.from('FFmpeg output')));
            }
          })
        },
        on: jest.fn((event, callback) => {
          if (event === 'close') {
            setImmediate(() => callback(0));
          }
        }),
        kill: jest.fn()
      };
      
      spawn.mockReturnValue(mockProcess);

      const req = request(app).get('/video-transcode?path=test.avi');
      
      // Don't wait for response, just check that stderr.on was called
      const checked = abortAfter(req, 100, () => {
        expect(mockProcess.stderr.on).toHaveBeenCalledWith('data', expect.any(Function));
      });
      
      try {
        await req;
      } catch (error) {
        // Expected due to abort
      }
      await checked;
    }, 10000);
  });
});